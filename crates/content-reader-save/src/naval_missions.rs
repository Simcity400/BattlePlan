
use std::{collections::BTreeMap, io};

use super::{
    Decimal, Item, block, boolean, field, integer, invalid, object_id, scalar, typed_handle,
};

mod patrol_inputs;
mod raiding_grid;
mod spotting_cache;
pub(crate) use patrol_inputs::patrol_inputs;
pub use patrol_inputs::{PatrolMissionFields, PatrolMissionSave};
pub(crate) use raiding_grid::raiding_grid;
pub use raiding_grid::{RaidingGridFields, RaidingGridSave};
pub use spotting_cache::MissionSpottingCaches;
pub(crate) use spotting_cache::spotting_caches;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub patrol_inputs: Option<PatrolMissionSave>,
    pub spotting_caches: Option<MissionSpottingCaches>,
    pub raiding_grid: Option<RaidingGridSave>,
    pub task_forces: BTreeMap<u64, TaskForce>,
    pub fleet_leaders: BTreeMap<u64, Option<u64>>,
    pub presence: BTreeMap<Vec<u8>, BTreeMap<u32, Vec<i32>>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskForce {
    pub fleet: u64,
    pub mission: i32,
    pub underway_replenishment: Option<bool>,
    pub fuel: Option<Decimal>,
    pub requested: Option<Decimal>,
    pub headquarters: usize,
    pub convoys: Option<i32>,
}

pub fn parse(items: &[Item]) -> io::Result<Pack> {
    parse_with_countries(items, super::CountriesView::from_root(items)?)
}

pub(super) fn parse_with_countries(
    _items: &[Item],
    countries: super::CountriesView<'_>,
) -> io::Result<Pack> {
    let mut pack = Pack::default();
    for country in countries.iter() {
        let tag = country
            .key
            .as_deref()
            .filter(|tag| !tag.is_empty())
            .ok_or_else(|| invalid("country has no tag"))?;
        let fields = block(&country.value)?;
        if let Some(navy) = field(fields, b"strategic_navy")? {
            let mut rings = BTreeMap::new();
            if let Some(history) = field(block(navy)?, b"convoy_escort_presence_history")? {
                for ring in block(history)? {
                    let region = ring
                        .key
                        .as_deref()
                        .ok_or_else(|| invalid("presence ring has no region"))?;
                    let region = integer::<u32>(region)?;
                    let values = block(&ring.value)?
                        .iter()
                        .map(|entry| {
                            if entry.key.is_some() {
                                return Err(invalid("presence ring has a keyed entry"));
                            }
                            integer::<i32>(scalar(&entry.value)?)
                        })
                        .collect::<io::Result<Vec<_>>>()?;
                    if rings.insert(region, values).is_some() {
                        return Err(invalid("duplicate presence ring region"));
                    }
                }
            }
            if pack.presence.insert(tag.to_vec(), rings).is_some() {
                return Err(invalid("duplicate strategic navy country"));
            }
        }
        let Some(units) = field(fields, b"units")? else {
            continue;
        };
        for fleet_item in block(units)?
            .iter()
            .filter(|item| item.key.as_deref() == Some(b"fleet"))
        {
            let fleet_fields = block(&fleet_item.value)?;
            let fleet = object_id(fleet_fields)?;
            let leader = field(fleet_fields, b"leader")?
                .map(typed_handle)
                .transpose()?;
            if pack.fleet_leaders.insert(fleet, leader).is_some() {
                return Err(invalid("duplicate full fleet handle in save"));
            }
            for task_item in fleet_fields
                .iter()
                .filter(|item| item.key.as_deref() == Some(b"task_force"))
            {
                let task_fields = block(&task_item.value)?;
                let id = object_id(task_fields)?;
                let mission = field(task_fields, b"mission")?
                    .map(block)
                    .transpose()?
                    .ok_or_else(|| invalid("saved task force lacks mission"))?;
                let decimal = |key: &[u8]| {
                    field(task_fields, key)?
                        .map(|value| Decimal::parse(scalar(value)?))
                        .transpose()
                };
                let task = TaskForce {
                    fleet,
                    mission: field(mission, b"mission")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?
                        .ok_or_else(|| invalid("saved mission lacks its kind"))?,
                    underway_replenishment: field(task_fields, b"underway_replenishment")?
                        .map(boolean)
                        .transpose()?,
                    fuel: decimal(b"fuel")?,
                    requested: decimal(b"requested")?,
                    headquarters: field(task_fields, b"naval_headquarter")?
                        .map(|value| block(value).map(<[Item]>::len))
                        .transpose()?
                        .unwrap_or(0),
                    convoys: field(mission, b"num_convoys_in_regions")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?,
                };
                if pack.task_forces.insert(id, task).is_some() {
                    return Err(invalid("duplicate full task force handle in save"));
                }
            }
        }
    }
    Ok(pack)
}
