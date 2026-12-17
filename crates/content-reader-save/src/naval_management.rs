use super::{
    CountriesView, Item, block, boolean, bytes, field, integer, invalid, object_id, scalar,
    typed_handle,
};
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub countries: BTreeMap<Vec<u8>, Country>,
    pub fleets: BTreeMap<u64, Fleet>,
    pub task_forces: BTreeMap<u64, TaskForce>,
    pub ships: BTreeMap<u64, Ship>,
    pub bases: Vec<Base>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Country {
    pub max_factories_for_repair: Option<i32>,
    pub max_allowed_dockyards_to_repair: Option<i32>,
    pub num_used_dockyards: Option<i32>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fleet {
    pub country: Vec<u8>,
    pub automated_homebase: Option<bool>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ship {
    pub country: Vec<u8>,
    pub refit_production_line: Option<u64>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskForce {
    pub country: Vec<u8>,
    pub repair_mode: Option<i32>,
    pub repair_split: bool,
    pub repair_target: Option<u32>,
    pub auto_reinforcement: bool,
    pub refit_variant: Option<u64>,
    pub refit_after_repair: Option<u64>,
    pub composition: Option<Composition>,
    pub merge_after_repair: Option<u64>,
    pub repair_children: Vec<u64>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Composition {
    pub requirements: Option<Vec<Entry>>,
    pub fulfillment: Option<Vec<Entry>>,
    pub template: Option<Vec<u8>>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub sub_unit: i32,
    pub role: i32,
    pub amount: i32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Base {
    pub country: Vec<u8>,
    pub province: i32,
    pub priority: i32,
    pub ships: Vec<u64>,
}

fn number<T: std::str::FromStr>(items: &[Item], key: &[u8]) -> io::Result<Option<T>> {
    field(items, key)?
        .map(|value| integer(scalar(value)?))
        .transpose()
}
fn flag(items: &[Item], key: &[u8]) -> io::Result<Option<bool>> {
    field(items, key)?.map(boolean).transpose()
}
fn reference(items: &[Item], key: &[u8]) -> io::Result<Option<u64>> {
    field(items, key)?.map(typed_handle).transpose()
}
fn integers(items: &[Item], key: &[u8]) -> io::Result<Vec<i32>> {
    field(items, key)?
        .map(|value| {
            block(value)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid(
                            "naval composition integer list contains a keyed value",
                        ));
                    }
                    integer(scalar(&item.value)?)
                })
                .collect()
        })
        .transpose()
        .map(Option::unwrap_or_default)
}
fn entries(items: &[Item]) -> io::Result<Vec<Entry>> {
    let units = integers(items, b"sub_units")?;
    let roles = integers(items, b"roles")?;
    let amounts = integers(items, b"amount")?;
    if units.len() != roles.len() || units.len() != amounts.len() {
        return Err(invalid(
            "naval composition parallel lists have different lengths",
        ));
    }
    Ok(units
        .into_iter()
        .zip(roles)
        .zip(amounts)
        .map(|((sub_unit, role), amount)| Entry {
            sub_unit,
            role,
            amount,
        })
        .collect())
}
fn composition(items: &[Item]) -> io::Result<Composition> {
    Ok(Composition {
        requirements: field(items, b"requirements")?
            .map(|value| entries(block(value)?))
            .transpose()?,
        fulfillment: field(items, b"fulfillment")?
            .map(|value| entries(block(value)?))
            .transpose()?,
        template: bytes(items, b"ai_taskforce_composition")?,
    })
}

pub(super) fn parse_with_countries(
    _items: &[Item],
    countries: CountriesView<'_>,
) -> io::Result<Pack> {
    let mut output = Pack::default();
    for item in countries.iter() {
        let tag = item
            .key
            .as_deref()
            .ok_or_else(|| invalid("naval repair country has no tag"))?;
        let items = block(&item.value)?;
        let mut country = Country::default();
        if let Some(production) = field(items, b"production")? {
            country.max_factories_for_repair =
                number(block(production)?, b"max_factories_for_repair")?;
        }
        if let Some(navy) = field(items, b"strategic_navy")? {
            let navy = block(navy)?;
            country.max_allowed_dockyards_to_repair =
                number(navy, b"max_allowed_dockyards_to_repair")?;
            country.num_used_dockyards = number(navy, b"num_used_dockyards")?;
            if let Some(bases) = field(navy, b"naval_base")? {
                for entry in block(bases)? {
                    let province = integer(
                        entry
                            .key
                            .as_deref()
                            .ok_or_else(|| invalid("naval repair base has no province key"))?,
                    )?;
                    let base = block(&entry.value)?;
                    let ships = field(base, b"ships_in_repair")?
                        .map(|value| {
                            block(value)?
                                .iter()
                                .map(|entry| {
                                    if entry.key.is_some() {
                                        return Err(invalid(
                                            "naval repair ship list contains a keyed entry",
                                        ));
                                    }
                                    typed_handle(&entry.value)
                                })
                                .collect::<io::Result<Vec<_>>>()
                        })
                        .transpose()?
                        .unwrap_or_default();
                    output.bases.push(Base {
                        country: tag.to_vec(),
                        province,
                        priority: number(base, b"priority")?.unwrap_or(1),
                        ships,
                    });
                }
            }
        }
        if output.countries.insert(tag.to_vec(), country).is_some() {
            return Err(invalid("duplicate naval repair country"));
        }
        let Some(units) = field(items, b"units")? else {
            continue;
        };
        for fleet in block(units)?
            .iter()
            .filter(|item| item.key.as_deref() == Some(b"fleet"))
        {
            let fleet = block(&fleet.value)?;
            if output
                .fleets
                .insert(
                    object_id(fleet)?,
                    Fleet {
                        country: tag.to_vec(),
                        automated_homebase: flag(fleet, b"automated_homebase")?,
                    },
                )
                .is_some()
            {
                return Err(invalid("duplicate naval repair fleet"));
            }
            for task in fleet
                .iter()
                .filter(|item| item.key.as_deref() == Some(b"task_force"))
            {
                let task = block(&task.value)?;
                let row = TaskForce {
                    country: tag.to_vec(),
                    repair_mode: number(task, b"repair_mode")?,
                    merge_after_repair: reference(task, b"merge_with_after_repair")?,
                    repair_children: task
                        .iter()
                        .filter(|item| item.key.as_deref() == Some(b"repair_child"))
                        .map(|item| typed_handle(&item.value))
                        .collect::<io::Result<Vec<_>>>()?,
                    repair_split: flag(task, b"repair_split")?.unwrap_or(false),
                    repair_target: number(task, b"repair_target")?,
                    auto_reinforcement: flag(task, b"auto_reinforcement")?.unwrap_or(false),
                    refit_variant: reference(task, b"refit_equipment_variant")?,
                    refit_after_repair: reference(task, b"refit_to_variant_after_repair")?,
                    composition: field(task, b"ai_taskforce_composition")?
                        .map(|value| composition(block(value)?))
                        .transpose()?,
                };
                if output.task_forces.insert(object_id(task)?, row).is_some() {
                    return Err(invalid("duplicate naval repair task force"));
                }
                for ship in task
                    .iter()
                    .filter(|item| item.key.as_deref() == Some(b"ship"))
                {
                    let ship = block(&ship.value)?;
                    if output
                        .ships
                        .insert(
                            object_id(ship)?,
                            Ship {
                                country: tag.to_vec(),
                                refit_production_line: reference(ship, b"refit_production_line")?,
                            },
                        )
                        .is_some()
                    {
                        return Err(invalid("duplicate naval refit ship"));
                    }
                }
            }
        }
    }
    Ok(output)
}
