use crate::{block, field, invalid, null_permitted_handle, scalar};
use content_reader_parser::parser::Item;
use std::io;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub advisor_slots: Vec<AdvisorSlot>,
    pub extracted: Option<crate::economy::ResourcePool>,
    pub projection_effects: Option<crate::Decimal>,
    pub minimum_upgrades: Vec<Vec<u8>>,
    pub doctrine_folders: Vec<Vec<u8>>,
    pub sharing_countries: Vec<Vec<u8>>,
    pub sharing_bonuses: Vec<crate::Decimal>,
    pub variables: Option<crate::intel::Variables>,
    pub research: Option<bool>,
    pub manpower_unlocked: Option<bool>,
    pub rules: Vec<Vec<u8>>,
    pub programmes: Vec<u64>,
    pub manpower: Vec<crate::construction::Manpower>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifier {
    pub name: Vec<u8>,
    pub entries: Vec<(Vec<u8>, crate::Decimal)>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdvisorSlot {
    pub owner: Option<Vec<u8>>,
    pub advisor: Option<Vec<u8>>,
    pub date: Option<i32>,
    pub modifier: Modifier,
    pub spymaster: Modifier,
}
fn modifier(items: &[Item]) -> io::Result<Modifier> {
    let mut value = Modifier::default();
    for item in items {
        let name = item
            .key
            .as_deref()
            .ok_or_else(|| invalid("unkeyed faction slot modifier"))?;
        if name == b"name" {
            value.name = scalar(&item.value)?.to_vec();
        } else {
            value
                .entries
                .push((name.to_vec(), crate::Decimal::parse(scalar(&item.value)?)?));
        }
    }
    Ok(value)
}
pub(crate) fn parse_pool(items: &[Item]) -> io::Result<crate::economy::ResourcePool> {
    items
        .iter()
        .map(|item| {
            let key = item
                .key
                .as_ref()
                .ok_or_else(|| invalid("faction resource amount is unkeyed"))?;
            Ok((key.clone(), crate::Decimal::parse(scalar(&item.value)?)?))
        })
        .collect()
}
pub(crate) fn parse(items: &[Item]) -> io::Result<Snapshot> {
    let mut result = Snapshot {
        extracted: field(items, b"extracted")?
            .map(|value| parse_pool(block(value)?))
            .transpose()?,
        projection_effects: field(items, b"power_projection_from_effects")?
            .map(|value| crate::Decimal::parse(scalar(value)?))
            .transpose()?,
        variables: field(items, b"variables")?
            .map(|value| crate::intel::parse_variables(block(value)?))
            .transpose()?,
        research: field(items, b"research")?.map(crate::boolean).transpose()?,
        manpower_unlocked: field(items, b"manpower")?.map(crate::boolean).transpose()?,
        ..Default::default()
    };
    if let Some(status) = field(items, b"rule_status")?
        && let Some(rules) = field(block(status)?, b"rules")?
    {
        for rule in block(rules)? {
            if rule.key.is_some() {
                return Err(invalid("faction rules must be an ordinary token list"));
            }
            result.rules.push(scalar(&rule.value)?.to_vec());
        }
    }
    if let Some(status) = field(items, b"faction_programs")?
        && let Some(programmes) = field(block(status)?, b"faction_programs")?
    {
        for programme in block(programmes)? {
            if programme.key.is_some() {
                return Err(invalid(
                    "faction programme references must be an ordinary list",
                ));
            }
            result
                .programmes
                .push(null_permitted_handle(&programme.value)?);
        }
    }
    if let Some(upgrades) = field(items, b"upgrades")?
        && let Some(sharing) = field(block(upgrades)?, b"tech_sharing_group")?
    {
        let sharing = block(sharing)?;
        if let Some(countries) = field(sharing, b"countries")? {
            result.sharing_countries = block(countries)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("faction sharing list item is keyed"));
                    }
                    Ok(scalar(&item.value)?.to_vec())
                })
                .collect::<io::Result<_>>()?;
        }
        if let Some(bonuses) = field(sharing, b"bonuses")? {
            result.sharing_bonuses = block(bonuses)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("faction sharing list item is keyed"));
                    }
                    crate::Decimal::parse(scalar(&item.value)?)
                })
                .collect::<io::Result<_>>()?;
        }
    }
    if let Some(upgrades) = field(items, b"upgrades")? {
        let upgrades = block(upgrades)?;
        if let Some(slots) = field(upgrades, b"slots")? {
            for slot in block(slots)? {
                if slot.key.is_some() {
                    return Err(invalid("keyed faction advisor slot"));
                }
                let fields = block(&slot.value)?;
                result.advisor_slots.push(AdvisorSlot {
                    owner: crate::bytes(fields, b"owner")?,
                    advisor: crate::bytes(fields, b"advisor")?,
                    date: field(fields, b"spymaster_change_date")?
                        .map(|date| crate::SavedDate::parse(scalar(date)?)?.engine_hour())
                        .transpose()?,
                    modifier: field(fields, b"modifier")?
                        .map(|value| modifier(block(value)?))
                        .transpose()?
                        .unwrap_or_default(),
                    spymaster: field(fields, b"spymaster")?
                        .map(|value| modifier(block(value)?))
                        .transpose()?
                        .unwrap_or_default(),
                });
            }
        }

        if let Some(values) = field(upgrades, b"member_upgrades")? {
            result.minimum_upgrades = block(values)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("faction sharing list item is keyed"));
                    }
                    Ok(scalar(&item.value)?.to_vec())
                })
                .collect::<io::Result<_>>()?;
        }
        if let Some(doctrine) = field(upgrades, b"doctrine")?
            && let Some(values) = field(block(doctrine)?, b"folder")?
        {
            result.doctrine_folders = block(values)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("faction sharing list item is keyed"));
                    }
                    Ok(scalar(&item.value)?.to_vec())
                })
                .collect::<io::Result<_>>()?;
        }
    }
    for pool in items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"manpower_pool"))
    {
        crate::construction::append_manpower(block(&pool.value)?, &mut result.manpower)?;
    }
    Ok(result)
}
