use super::*;

fn first_design(country: &content_reader_save::Country) -> io::Result<u64> {
    let pool = country
        .convoy_equipment
        .as_ref()
        .ok_or_else(|| invalid("convoy target save lacks its equipment pool"))?;
    Ok(pool
        .iter()
        .find(|entry| entry.amount.raw != 0)
        .map_or(0, |entry| {
            (u64::from(entry.id) << 32) | u64::from(entry.id_type)
        }))
}

pub(super) fn compare(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::NavalMissionTaskForces>()?;
    if !rows.iter().any(|row| row.raiding_convoy_variant.is_some()) {
        return Ok(());
    }
    let countries = country_context(frame)?;
    for row in rows {
        let Some(variant) = row.raiding_convoy_variant else {
            continue;
        };
        let raw = row
            .raiding_target_country
            .ok_or_else(|| invalid("convoy design has no recorded target country"))?;
        let (tag, reserved_target) = match countries.links.get(&raw) {
            Some(country) => (country.tag.as_slice(), false),
            None => {
                let [reserved] = frame.complete::<tables::ReservedCountryNaming>()? else {
                    return Err(invalid(
                        "convoy target requires one reserved country identity",
                    ));
                };
                (reserved.tag.as_slice(), true)
            }
        };
        if reserved_target
            && !save.country_emissions.as_ref().is_some_and(|emissions| {
                emissions.iter().any(|emission| {
                    emission.identity.actual == content_reader_save::ActualCountry::Reserved
                        && emission.identity.tag.as_slice() == tag
                })
            })
        {
            r.limitation("the target resolves to the reserved country, whose convoy pool has no authenticated country emission in this save; requires matched native observation", format!("NavalMissionTaskForces {}.raiding_convoy_variant", row.task_force));
            continue;
        }
        let Some(country) = save.countries.get(tag) else {
            return Err(invalid(
                "convoy target country is absent from authenticated save projection",
            ));
        };
        eq(
            r,
            &format!(
                "NavalMissionTaskForces {}.raiding_convoy_variant",
                row.task_force
            ),
            variant,
            first_design(country)?,
        );
    }
    r.limitation("convoy variant stat caches and current task-force stat caches are not serialized; compare these independent raw leaves with a matched native observation", "NavalMissionTaskForces raiding_convoy_surface_detection, raiding_convoy_sub_detection, raiding_convoy_visibility, raiding_convoy_maximum_speed, raiding_source_speed, raiding_source_terrain_class");
    r.limitation("the mission saves target references, while the recorded map operands retain their live resolved selection; saved references cannot certify live registry resolution or the selected target's runtime country/count/invasion operands", "NavalMissionTaskForces raiding_target_country, raiding_target_convoys, raiding_transport_invasion");
    Ok(())
}
