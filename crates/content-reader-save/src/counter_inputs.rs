
use std::{collections::BTreeMap, io};

use super::{
    Item, block, boolean, field, integer, integer_list, invalid, object_id, scalar, typed_handle,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub prides: BTreeMap<Vec<u8>, Option<u64>>,
    pub sent_volunteers: BTreeMap<Vec<u8>, Vec<u64>>,
    pub sent_expeditionaries: BTreeMap<Vec<u8>, Vec<u64>>,
    pub first_divisions: BTreeMap<Vec<u8>, u64>,
    pub division_orders: BTreeMap<Vec<u8>, Vec<u64>>,
    pub fleet_orders: BTreeMap<Vec<u8>, Vec<u64>>,
    pub fleets: BTreeMap<u64, Fleet>,
    pub task_forces: BTreeMap<u64, TaskForce>,
    pub naval_transfers: BTreeMap<u64, Vec<u64>>,
    pub naval_transfer_inputs: BTreeMap<u64, NavalTransfer>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavalTransfer {
    pub source: Option<u32>,
    pub combat: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fleet {
    pub owner: Vec<u8>,
    pub color: Option<Vec<i64>>,
    pub strategic_regions: Option<Vec<u32>>,
    pub task_forces: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskForce {
    pub fleet: u64,
    pub is_in_regions: Option<bool>,
    pub engagement_rule: Option<i32>,
    pub bombardment_region: Option<u32>,
    pub spotting_region: Option<u32>,
    pub accessible_regions: Option<Vec<u32>>,
    pub repair_parent: Option<u64>,
    pub detached_activity: Option<Vec<u8>>,
    pub repair_last_mission: Option<i32>,
    pub attached_headquarters: usize,
    pub spotters: Vec<u64>,
    pub strike_force_target: Option<u64>,
    pub target_ship_types: Vec<Vec<u8>>,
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
        let sent = field(fields, b"volunteers_sent")?
            .map(|value| {
                block(value)?
                    .iter()
                    .map(|entry| {
                        if entry.key.is_some() {
                            return Err(invalid("keyed volunteers_sent entry"));
                        }
                        super::null_permitted_handle(&entry.value)
                    })
                    .collect::<io::Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        pack.sent_volunteers.insert(tag.to_vec(), sent);
        let expeditionaries = field(fields, b"expeditionaries_sent")?
            .map(|value| {
                block(value)?
                    .iter()
                    .map(|entry| {
                        if entry.key.is_some() {
                            return Err(invalid("keyed expeditionaries_sent entry"));
                        }
                        super::null_permitted_handle(&entry.value)
                    })
                    .collect::<io::Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        pack.sent_expeditionaries
            .insert(tag.to_vec(), expeditionaries);
        let pride = field(fields, b"pride_of_the_fleet")?
            .map(typed_handle)
            .transpose()?;
        if pack.prides.insert(tag.to_vec(), pride).is_some() {
            return Err(invalid("duplicate country tag in save"));
        }
        if let Some(navy) = field(fields, b"strategic_navy")? {
            for transfer in block(navy)?
                .iter()
                .filter(|item| item.key.as_deref() == Some(b"naval_transport"))
            {
                let transfer = block(&transfer.value)?;
                let units = transfer
                    .iter()
                    .filter(|item| item.key.as_deref() == Some(b"unit"))
                    .map(|item| typed_handle(&item.value))
                    .collect::<io::Result<Vec<_>>>()?;
                let handle = object_id(transfer)?;
                let inputs = NavalTransfer {
                    source: field(transfer, b"province")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?,
                    combat: field(transfer, b"combat")?
                        .map(|value| {
                            block(value)?
                                .iter()
                                .map(|entry| {
                                    if entry.key.is_some() {
                                        return Err(invalid("keyed naval transfer combat entry"));
                                    }
                                    super::null_permitted_handle(&entry.value)
                                })
                                .collect::<io::Result<Vec<_>>>()
                        })
                        .transpose()?
                        .unwrap_or_default(),
                };
                if pack.naval_transfers.insert(handle, units).is_some() {
                    return Err(invalid("duplicate naval transfer handle in save"));
                }
                pack.naval_transfer_inputs.insert(handle, inputs);
            }
        }
        pack.fleet_orders.insert(tag.to_vec(), Vec::new());
        let Some(units) = field(fields, b"units")? else {
            pack.division_orders.insert(tag.to_vec(), Vec::new());
            continue;
        };
        let divisions = block(units)?
            .iter()
            .filter(|item| item.keyword_is("division"))
            .map(|item| object_id(block(&item.value)?))
            .collect::<io::Result<Vec<_>>>()?;
        if let Some(&division) = divisions.first() {
            pack.first_divisions.insert(tag.to_vec(), division);
        }
        pack.division_orders.insert(tag.to_vec(), divisions);
        for fleet_item in block(units)?
            .iter()
            .filter(|item| item.key.as_deref() == Some(b"fleet"))
        {
            let fleet_fields = block(&fleet_item.value)?;
            let id = object_id(fleet_fields)?;
            pack.fleet_orders.get_mut(tag).unwrap().push(id);
            let mut fleet = Fleet {
                owner: tag.to_vec(),
                color: field(fleet_fields, b"color")?
                    .map(|value| {
                        block(value)?
                            .iter()
                            .map(|entry| {
                                if entry.key.is_some() {
                                    return Err(invalid("fleet color has keyed entry"));
                                }
                                integer::<i64>(scalar(&entry.value)?)
                            })
                            .collect::<io::Result<Vec<_>>>()
                    })
                    .transpose()?,
                strategic_regions: field(fleet_fields, b"strategic_region")?
                    .is_some()
                    .then(|| integer_list(fleet_fields, b"strategic_region"))
                    .transpose()?,
                task_forces: Vec::new(),
            };
            for task_item in fleet_fields
                .iter()
                .filter(|item| item.key.as_deref() == Some(b"task_force"))
            {
                let task_fields = block(&task_item.value)?;
                let task_id = object_id(task_fields)?;
                fleet.task_forces.push(task_id);
                let mission = field(task_fields, b"mission")?
                    .map(block)
                    .transpose()?
                    .ok_or_else(|| invalid("saved task force lacks mission"))?;
                let task = TaskForce {
                    fleet: id,
                    is_in_regions: field(mission, b"is_in_regions")?.map(boolean).transpose()?,
                    engagement_rule: field(mission, b"navy_engagement_rule")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?,
                    bombardment_region: field(mission, b"bombardment_region")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?,
                    spotting_region: field(mission, b"spotting_region")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?,
                    accessible_regions: field(mission, b"accessible_regions")?
                        .is_some()
                        .then(|| integer_list(mission, b"accessible_regions"))
                        .transpose()?,
                    repair_parent: field(task_fields, b"repair_parent")?
                        .map(typed_handle)
                        .transpose()?,
                    detached_activity: field(task_fields, b"detached_activity")?
                        .map(|value| scalar(value).map(<[u8]>::to_vec))
                        .transpose()?,
                    repair_last_mission: field(task_fields, b"repair_last_mission")?
                        .map(|value| integer(scalar(value)?))
                        .transpose()?,
                    attached_headquarters: match field(task_fields, b"naval_headquarter")? {
                        Some(value) => {
                            let entries = block(value)?;
                            for entry in entries {
                                if entry.key.is_some() {
                                    return Err(invalid("naval_headquarter has a keyed entry"));
                                }
                                typed_handle(&entry.value)?;
                            }
                            entries.len()
                        }
                        None => 0,
                    },
                    spotters: task_fields
                        .iter()
                        .filter(|item| item.key.as_deref() == Some(b"spotters"))
                        .map(|item| super::null_permitted_handle(&item.value))
                        .collect::<io::Result<Vec<_>>>()?,
                    strike_force_target: field(mission, b"strike_force_target")?
                        .map(super::null_permitted_handle)
                        .transpose()?,
                    target_ship_types: field(task_fields, b"target_ship_types")?
                        .map(|value| {
                            block(value)?
                                .iter()
                                .map(|item| {
                                    if item.key.is_some() {
                                        return Err(invalid("keyed target_ship_types entry"));
                                    }
                                    scalar(&item.value).map(<[u8]>::to_vec)
                                })
                                .collect::<io::Result<Vec<_>>>()
                        })
                        .transpose()?
                        .unwrap_or_default(),
                };
                if pack.task_forces.insert(task_id, task).is_some() {
                    return Err(invalid("duplicate full task force handle in save"));
                }
            }
            if pack.fleets.insert(id, fleet).is_some() {
                return Err(invalid("duplicate full fleet handle in save"));
            }
        }
    }
    Ok(pack)
}
