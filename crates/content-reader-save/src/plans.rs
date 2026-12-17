use super::{
    BTreeMap, BTreeSet, Decimal, Item, block, boolean, bytes, field, integer, integer_list,
    invalid, object_id, required_block, required_bytes, scalar, typed_handle,
};
use std::io;

const ORDERS_GROUP_REFERENCE_TYPE: u32 = 53;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub front: Option<u64>,
    pub section: u32,
    pub segment_start: Option<i32>,
    pub segment_end: Option<i32>,
    pub blitz: bool,
    pub withdraw: bool,
    pub fallback: bool,
    pub virtual_order: bool,
    pub route_is_ok: bool,
    pub has_child: Option<bool>,
    pub child_fronts: Vec<ChildFront>,
    pub owner_override: u64,
    pub assigned: Vec<u64>,
    pub order_type: i32,
    pub successors: Vec<u32>,
    pub names: [Vec<u8>; 6],
    pub preparation: Option<Decimal>,
    pub invasion_transports: Option<i32>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChildFront {
    pub group: u64,
    pub segment_start: i32,
    pub segment_end: i32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Front {
    pub section_ids: Vec<u32>,
    pub section_ends: Vec<u32>,
    pub pairs: Vec<u32>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tables {
    pub orders: BTreeMap<(u64, u32), Order>,
    pub fronts: BTreeMap<u64, Front>,
    pub colors: BTreeMap<u64, Option<Vec<u32>>>,
    pub group_names: BTreeMap<u64, Option<Vec<u8>>>,
    pub group_orders: BTreeMap<u64, [Vec<u32>; 2]>,
}
fn flag(items: &[Item], key: &[u8]) -> io::Result<bool> {
    Ok(field(items, key)?
        .map(boolean)
        .transpose()?
        .unwrap_or(false))
}
fn optional_int(items: &[Item], key: &[u8]) -> io::Result<Option<i32>> {
    field(items, key)?.map(|v| integer(scalar(v)?)).transpose()
}
fn repeated_ids(items: &[Item], key: &[u8]) -> io::Result<Vec<u32>> {
    items
        .iter()
        .filter(|item| item.key.as_deref() == Some(key))
        .map(|item| integer(scalar(&item.value)?))
        .collect()
}

fn child_fronts(items: &[Item]) -> io::Result<Vec<ChildFront>> {
    let Some(value) = field(items, b"child_front_ratios")? else {
        return Ok(Vec::new());
    };
    block(value)?
        .iter()
        .map(|entry| {
            if entry.key.is_some() {
                return Err(invalid("saved child_front_ratios entry is not anonymous"));
            }
            let fields = block(&entry.value)?;
            let group = typed_handle(
                field(fields, b"group")?.ok_or_else(|| invalid("saved child front lacks group"))?,
            )?;
            if group as u32 != ORDERS_GROUP_REFERENCE_TYPE {
                return Err(invalid("saved child front group has wrong reference type"));
            }
            Ok(ChildFront {
                group,
                segment_start: integer(&required_bytes(fields, b"pair_section_start")?)?,
                segment_end: integer(&required_bytes(fields, b"pair_section_end")?)?,
            })
        })
        .collect()
}

fn invasion_transports(items: &[Item], order_type: i32) -> io::Result<Option<i32>> {
    if order_type != 3 {
        return Ok(None);
    }
    let subscriber = required_block(items, b"convoys")?;
    integer(&required_bytes(subscriber, b"convoys")?).map(Some)
}
const NAME_KEYS: [&[u8]; 6] = [
    b"prefix",
    b"operation",
    b"first",
    b"second",
    b"unique",
    b"postfix",
];

impl Tables {
    pub(super) fn country(&mut self, country: &[Item]) -> io::Result<()> {
        let Some(theatres) = field(country, b"theatres")? else {
            return Ok(());
        };
        for theatre in block(theatres)?
            .iter()
            .filter(|i| i.key.as_deref() == Some(b"theatre"))
        {
            for item in block(&theatre.value)? {
                match item.key.as_deref() {
                    Some(b"front") => {
                        let items = block(&item.value)?;
                        let handle = object_id(items)?;
                        if handle as u32 != 66 {
                            return Err(invalid("saved front has wrong reference type"));
                        }
                        let mut front = Front::default();
                        let mut ids = BTreeSet::new();
                        for section in items
                            .iter()
                            .filter(|i| i.key.as_deref() == Some(b"section"))
                        {
                            let section = block(&section.value)?;
                            let id = integer::<i32>(&required_bytes(section, b"id")?)? as u32;
                            if !ids.insert(id) {
                                return Err(invalid("duplicate saved front section"));
                            }
                            let pairs = integer_list(section, b"sorted_pairs")?;
                            if !pairs.len().is_multiple_of(2) {
                                return Err(invalid("saved front has incomplete province pair"));
                            }
                            front.section_ids.push(id);
                            front.pairs.extend(pairs);
                            front.section_ends.push(
                                u32::try_from(front.pairs.len())
                                    .map_err(|_| invalid("saved front pair count overflow"))?,
                            );
                        }
                        if self.fronts.insert(handle, front).is_some() {
                            return Err(invalid("duplicate saved front reference"));
                        }
                    }
                    Some(b"orders_group" | b"field_marshal_group") => {
                        let group = block(&item.value)?;
                        let handle = object_id(group)?;
                        if handle as u32 != ORDERS_GROUP_REFERENCE_TYPE {
                            return Err(invalid("saved plan group has wrong reference type"));
                        }
                        let color = field(group, b"color")?
                            .map(|_| integer_list(group, b"color"))
                            .transpose()?;
                        if color
                            .as_ref()
                            .is_some_and(|v| v.len() != 3 || v.iter().any(|v| *v > 255))
                        {
                            return Err(invalid("saved group RGB color invalid"));
                        }
                        if self.colors.insert(handle, color).is_some() {
                            return Err(invalid("duplicate saved plan group"));
                        }
                        self.group_names.insert(handle, bytes(group, b"name")?);
                        for item in group.iter().filter(|i| {
                            matches!(
                                i.key.as_deref(),
                                Some(b"order_instance" | b"fallback" | b"virtual_fallback")
                            )
                        }) {
                            let items = block(&item.value)?;
                            let instance = integer(&required_bytes(items, b"instance_id")?)?;
                            let list = match item.key.as_deref() {
                                Some(b"order_instance") => Some(0),
                                Some(b"fallback") => Some(1),
                                _ => None,
                            };
                            if let Some(list) = list {
                                self.group_orders.entry(handle).or_default()[list].push(instance);
                            }
                            let assigned = items
                                .iter()
                                .filter(|i| i.key.as_deref() == Some(b"scheduled_member"))
                                .map(|i| typed_handle(&i.value))
                                .collect::<io::Result<_>>()?;
                            let order_type = optional_int(items, b"type")?.unwrap_or(0);
                            let order = Order {
                                front: field(items, b"root_front")?
                                    .map(typed_handle)
                                    .transpose()?,
                                section: optional_int(items, b"root_section")?.unwrap_or(0) as u32,
                                segment_start: optional_int(items, b"sorted_pairs_from")?,
                                segment_end: optional_int(items, b"sorted_pairs_to")?,
                                blitz: flag(items, b"blitz")?,
                                withdraw: flag(items, b"withdraw")?,
                                fallback: flag(items, b"fallback")?,
                                virtual_order: flag(items, b"virtual_order")?,
                                route_is_ok: flag(items, b"route_is_ok")?,
                                has_child: field(items, b"manage_child_sections")?
                                    .map(boolean)
                                    .transpose()?,
                                child_fronts: child_fronts(items)?,
                                owner_override: field(items, b"owner")?
                                    .map(typed_handle)
                                    .transpose()?
                                    .unwrap_or(0),
                                assigned,
                                order_type,
                                successors: repeated_ids(items, b"order_children")?,
                                names: {
                                    let mut names: [Vec<u8>; 6] = Default::default();
                                    for (name, key) in names.iter_mut().zip(NAME_KEYS) {
                                        *name = bytes(items, key)?.unwrap_or_default();
                                    }
                                    names
                                },
                                preparation: bytes(items, b"time")?
                                    .map(|text| Decimal::parse(&text))
                                    .transpose()?,
                                invasion_transports: invasion_transports(items, order_type)?,
                            };
                            if self.orders.insert((handle, instance), order).is_some() {
                                return Err(invalid("duplicate saved plan order"));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
