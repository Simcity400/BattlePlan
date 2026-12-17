use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RaidingGridFields {
    pub spotting: Option<Decimal>,
    pub region: Option<u32>,
}
pub type RaidingGridSave = BTreeMap<u64, RaidingGridFields>;

pub(crate) fn raiding_grid(
    countries: super::super::CountriesView<'_>,
    keys: [&[u8]; 2],
) -> io::Result<RaidingGridSave> {
    if keys.iter().any(|key| key.is_empty()) || keys[0] == keys[1] {
        return Err(invalid("raiding grid save keys unavailable or aliased"));
    }
    let mut rows = BTreeMap::new();
    for country in countries.iter() {
        let country_fields = block(&country.value)?;
        let Some(units) = field(country_fields, b"units")? else {
            continue;
        };
        for fleet in block(units)?
            .iter()
            .filter(|item| item.key.as_deref() == Some(b"fleet"))
        {
            for task in block(&fleet.value)?
                .iter()
                .filter(|item| item.key.as_deref() == Some(b"task_force"))
            {
                let fields = block(&task.value)?;
                let id = object_id(fields)?;
                let mission = field(fields, b"mission")?
                    .ok_or_else(|| invalid("saved task force lacks mission"))?;
                let mission = block(mission)?;
                let spotting = field(mission, keys[0])?
                    .map(|value| Decimal::parse(scalar(value)?))
                    .transpose()?;
                if spotting.as_ref().is_some_and(|value| value.raw == 0) {
                    return Err(invalid("saved retained raiding spotting explicitly zero"));
                }
                let region = field(mission, keys[1])?
                    .map(|value| integer(scalar(value)?))
                    .transpose()?;
                if rows
                    .insert(id, RaidingGridFields { spotting, region })
                    .is_some()
                {
                    return Err(invalid(
                        "duplicate full task force in raiding grid save view",
                    ));
                }
            }
        }
    }
    Ok(rows)
}
