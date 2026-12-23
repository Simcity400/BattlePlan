
use super::Fact;

pub(crate) fn organisation_warning_value(threshold: i64, maximum_organisation: i64) -> Fact<i64> {
    let adjusted = threshold.wrapping_mul(10_000_000) / 100_000;
    if maximum_organisation == 0
        || (adjusted as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc
    {
        return Ok(0xffff_ffff);
    }
    adjusted
        .wrapping_mul(100_000)
        .checked_div(maximum_organisation)
        .ok_or_else(|| "low-organisation division would overflow".into())
}

pub fn can_advance(
    text: &mut String,
    strength: Fact<i64>,
    strength_threshold: Fact<i64>,
    mut organisation: impl FnMut() -> Fact<i64>,
    mut organisation_threshold: impl FnMut() -> Fact<i64>,
    mut maximum_organisation: impl FnMut() -> Fact<i64>,
    mut format_warning: impl FnMut(&str, i64) -> Fact<String>,
) -> Fact<bool> {
    let threshold = strength_threshold?;
    if strength? < threshold {
        *text = format_warning("NO_STRENGTH_TO_FIGHT", threshold)?;
        return Ok(false);
    }
    let threshold = organisation_threshold()?;
    if organisation()? >= threshold {
        return Ok(true);
    }
    let value = organisation_warning_value(threshold, maximum_organisation()?)?;
    *text = format_warning("NO_ORG_TO_FIGHT", value)?;
    Ok(false)
}
