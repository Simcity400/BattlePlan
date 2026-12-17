use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatrolMissionFields {
    pub target: Option<u64>,
    pub progress: Option<Decimal>,
    pub chance: Option<Decimal>,
}

pub type PatrolMissionSave = BTreeMap<u64, PatrolMissionFields>;

pub(crate) fn patrol_inputs(
    countries: super::super::CountriesView<'_>,
    keys: [&[u8]; 3],
) -> io::Result<PatrolMissionSave> {
    if keys.iter().any(|key| key.is_empty())
        || keys
            .iter()
            .enumerate()
            .any(|(index, key)| keys[..index].contains(key))
    {
        return Err(invalid("patrol mission save keys unavailable or aliased"));
    }
    let mut result = BTreeMap::new();
    for country in countries.iter() {
        let Some(units) = field(block(&country.value)?, b"units")? else {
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
                let mission = block(
                    field(fields, b"mission")?
                        .ok_or_else(|| invalid("saved task force lacks mission"))?,
                )?;
                let target = field(mission, keys[0])?.map(typed_handle).transpose()?;
                if target == Some(0) {
                    return Err(invalid("saved patrol target explicitly null"));
                }
                let decimal = |key| -> io::Result<Option<Decimal>> {
                    let value = field(mission, key)?
                        .map(|value| Decimal::parse(scalar(value)?))
                        .transpose()?;
                    if value.as_ref().is_some_and(|value| value.raw == 0) {
                        return Err(invalid("saved patrol word explicitly zero"));
                    }
                    Ok(value)
                };
                let row = PatrolMissionFields {
                    target,
                    progress: decimal(keys[1])?,
                    chance: decimal(keys[2])?,
                };
                if result.insert(id, row).is_some() {
                    return Err(invalid(
                        "duplicate full task force in patrol mission save view",
                    ));
                }
            }
        }
    }
    Ok(result)
}
