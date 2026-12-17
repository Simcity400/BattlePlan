
use std::io;

use super::{
    Item, SavedDate, block, field, integer, invalid, production, required_block, required_bytes,
    typed_handle,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub countries: Vec<CountryLog>,
    pub battles: Vec<Battle>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battle {
    pub id: i32,
    pub ref_count: i32,
    pub date: i32,
    pub province: Option<u32>,
    pub defensive_victory: Option<bool>,
    pub snow: Option<bool>,
    pub overrun: Option<bool>,
    pub player_is_attacker: bool,
    pub attacker: BattleSide,
    pub defender: BattleSide,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleSide {
    pub manpower: Option<i32>,
    pub air_factor: Option<super::Decimal>,
    pub equipment: Option<production::Pool>,
    pub captured_by_enemy: Option<production::Pool>,
    pub recovered: Option<production::Pool>,
    pub modifiers: Vec<(i32, i32)>,
    pub tags: Vec<Vec<u8>>,
    pub leader: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountryLog {
    pub tag: Vec<u8>,
    pub groups: Vec<GroupLog>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupLog {
    pub group: u64,
    pub losses: Vec<Month>,
    pub recovered: Vec<Month>,
    pub enemy: Vec<Month>,
    pub manpower: Vec<ManpowerMonth>,
    pub templates: Vec<TemplateMonth>,
    pub battles: Vec<BattleReference>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManpowerMonth {
    pub reason: i32,
    pub date: i32,
    pub losses: [i32; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateMonth {
    pub template: u64,
    pub date: i32,
    pub wins: i32,
    pub total: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleReference {
    pub id: i32,
    pub attacker: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Month {
    pub reason: i32,
    pub date: i32,
    pub pool: production::Pool,
}

pub fn parse(items: &[Item]) -> io::Result<Pack> {
    let mut pack = Pack::default();
    for item in items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"combat_log"))
    {
        pack.countries.push(parse_country(block(&item.value)?)?);
    }
    for item in items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"combat_data_entry"))
    {
        let values = block(&item.value)?;
        let data = required_block(values, b"combat_data")?;
        pack.battles.push(Battle {
            id: integer(&required_bytes(values, b"id")?)?,
            ref_count: integer(&required_bytes(values, b"ref_count")?)?,
            date: SavedDate::parse(&required_bytes(data, b"date")?)?.engine_hour()?,
            province: super::bytes(data, b"province")?
                .map(|v| integer(&v))
                .transpose()?,
            defensive_victory: field(data, b"defensive_victory")?
                .map(super::boolean)
                .transpose()?,
            snow: field(data, b"snow")?.map(super::boolean).transpose()?,
            overrun: field(data, b"overrun")?.map(super::boolean).transpose()?,
            player_is_attacker: super::boolean(
                field(data, b"player_is_attacker")?
                    .ok_or_else(|| invalid("combat data lacks player side"))?,
            )?,
            attacker: parse_battle_side(required_block(data, b"attacker")?)?,
            defender: parse_battle_side(required_block(data, b"defender")?)?,
        });
    }
    Ok(pack)
}

pub(crate) fn parse_battle_side(items: &[Item]) -> io::Result<BattleSide> {
    let mut modifiers = Vec::new();
    if let Some(values) = field(items, b"modifier_hours")? {
        for entry in block(values)? {
            if entry.key.is_some() {
                return Err(invalid("combat modifier hours has a named entry"));
            }
            let fields = block(&entry.value)?;
            modifiers.push((
                integer(&required_bytes(fields, b"modifier")?)?,
                integer(&required_bytes(fields, b"time")?)?,
            ));
        }
    }
    let tags = field(items, b"tags")?
        .map(|value| {
            block(value)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("combat data country tag is named"));
                    }
                    Ok(super::scalar(&item.value)?.to_vec())
                })
                .collect::<io::Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    Ok(BattleSide {
        manpower: super::bytes(items, b"manpower_lost")?
            .map(|v| integer(&v))
            .transpose()?,
        air_factor: super::decimal(items, b"manpower_lost_air_factor")?,
        equipment: field(items, b"equipment_lost")?
            .map(|v| production::parse_pool(block(v)?))
            .transpose()?,
        captured_by_enemy: field(items, b"equipment_captured_by_enemy")?
            .map(|v| production::parse_pool(block(v)?))
            .transpose()?,
        recovered: field(items, b"equipment_recovered")?
            .map(|v| production::parse_pool(block(v)?))
            .transpose()?,
        modifiers,
        tags,
        leader: field(items, b"leader")?.map(typed_handle).transpose()?,
    })
}

fn parse_country(items: &[Item]) -> io::Result<CountryLog> {
    let tag = required_bytes(items, b"tag")?;
    let mut groups = Vec::new();
    for item in items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"log"))
    {
        groups.push(parse_group(block(&item.value)?)?);
    }
    Ok(CountryLog { tag, groups })
}

fn parse_group(items: &[Item]) -> io::Result<GroupLog> {
    let group = typed_handle(
        field(items, b"group")?.ok_or_else(|| invalid("saved combat log lacks its group"))?,
    )?;
    let mut losses = Vec::new();
    let mut recovered = Vec::new();
    let mut enemy = Vec::new();
    let mut manpower = Vec::new();
    let mut templates = Vec::new();
    let mut battles = Vec::new();
    for item in items {
        match item.key.as_deref() {
            Some(b"equipment") => losses.push(parse_month(block(&item.value)?)?),
            Some(b"equipment_recovered") => recovered.push(parse_month(block(&item.value)?)?),
            Some(b"enemy_equipment") => enemy.push(parse_month(block(&item.value)?)?),
            Some(b"manpower") => {
                let values = block(&item.value)?;
                let losses = required_block(values, b"mp_losses")?;
                let losses: Vec<i32> = losses
                    .iter()
                    .map(|value| {
                        if value.key.is_some() {
                            return Err(invalid("combat log manpower has a named counter"));
                        }
                        integer(super::scalar(&value.value)?)
                    })
                    .collect::<io::Result<_>>()?;
                manpower.push(ManpowerMonth {
                    reason: integer(&required_bytes(values, b"reason")?)?,
                    date: SavedDate::parse(&required_bytes(values, b"date")?)?.engine_hour()?,
                    losses: losses
                        .try_into()
                        .map_err(|_| invalid("combat log manpower needs three counters"))?,
                });
            }
            Some(b"division_template") => {
                let values = block(&item.value)?;
                templates.push(TemplateMonth {
                    template: typed_handle(
                        field(values, b"division")?
                            .ok_or_else(|| invalid("combat log template reference missing"))?,
                    )?,
                    date: SavedDate::parse(&required_bytes(values, b"date")?)?.engine_hour()?,
                    wins: integer(&required_bytes(values, b"win")?)?,
                    total: integer(&required_bytes(values, b"total")?)?,
                });
            }
            Some(b"combat_data_index") => {
                let values = block(&item.value)?;
                battles.push(BattleReference {
                    id: integer(&required_bytes(values, b"id")?)?,
                    attacker: super::boolean(
                        field(values, b"attacker")?
                            .ok_or_else(|| invalid("combat log battle side missing"))?,
                    )?,
                });
            }
            _ => {}
        }
    }
    Ok(GroupLog {
        group,
        losses,
        recovered,
        enemy,
        manpower,
        templates,
        battles,
    })
}

fn parse_month(items: &[Item]) -> io::Result<Month> {
    Ok(Month {
        reason: integer(&required_bytes(items, b"reason")?)?,
        date: SavedDate::parse(&required_bytes(items, b"date")?)?.engine_hour()?,
        pool: production::parse_pool(required_block(items, b"equipment")?)?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observer {
    pub side: BattleSide,
    pub activities: Vec<Activity>,
    pub leaders: Vec<(u64, i32)>,
    pub damage: Vec<ObserverDamage>,
    pub total_damage: Option<super::Decimal>,
    pub progress: Option<super::Decimal>,
    pub counters: Vec<i32>,
    pub snow: Option<bool>,
    pub victory: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObserverDamage {
    pub from: Vec<u8>,
    pub receiver: Vec<u8>,
    pub to: Vec<u8>,
    pub value: super::Decimal,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub group: u64,
    pub templates: Vec<u64>,
    pub units: Vec<u64>,
    pub strength: Vec<super::Decimal>,
    pub equipment: Option<production::Pool>,
    pub dealer: Option<Vec<u8>>,
    pub taker: Option<Vec<u8>>,
}
fn anonymous<T>(
    items: &[Item],
    key: &[u8],
    mut parse: impl FnMut(&super::Value) -> io::Result<T>,
) -> io::Result<Vec<T>> {
    field(items, key)?
        .map(|value| {
            block(value)?
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("combat observer array entry is named"));
                    }
                    parse(&item.value)
                })
                .collect()
        })
        .transpose()
        .map(Option::unwrap_or_default)
}
pub(crate) fn parse_observer(items: &[Item]) -> io::Result<Observer> {
    let mut activities = Vec::new();
    let mut leaders = Vec::new();
    let mut damage = Vec::new();
    for item in items {
        match item.key.as_deref() {
            Some(b"group") => {
                let fields = block(&item.value)?;
                let activity = Activity {
                    group: typed_handle(
                        field(fields, b"group")?.ok_or_else(|| invalid("activity lacks group"))?,
                    )?,
                    templates: anonymous(fields, b"division_template", typed_handle)?,
                    units: anonymous(fields, b"enemy_dmg_units", typed_handle)?,
                    strength: anonymous(fields, b"enemy_dmg_str", |v| {
                        super::Decimal::parse(super::scalar(v)?)
                    })?,
                    equipment: field(fields, b"damaged_equipment")?
                        .map(|v| production::parse_pool(block(v)?))
                        .transpose()?,
                    dealer: super::bytes(fields, b"damage_dealer")?,
                    taker: super::bytes(fields, b"damage_taker")?,
                };
                if activity.units.len() != activity.strength.len() {
                    return Err(invalid("activity damage arrays differ"));
                }
                activities.push(activity);
            }
            Some(b"leader_hours") => {
                let fields = block(&item.value)?;
                leaders.push((
                    typed_handle(
                        field(fields, b"leader")?
                            .ok_or_else(|| invalid("observer lacks leader"))?,
                    )?,
                    integer(&required_bytes(fields, b"time")?)?,
                ));
            }
            Some(b"damage") => {
                let fields = block(&item.value)?;
                damage.push(ObserverDamage {
                    from: required_bytes(fields, b"from")?,
                    receiver: required_bytes(fields, b"receiver")?,
                    to: required_bytes(fields, b"to")?,
                    value: super::Decimal::parse(&required_bytes(fields, b"value")?)?,
                });
            }
            _ => (),
        }
    }
    let counters = anonymous(items, b"modifier_hours", |v| integer(super::scalar(v)?))?;
    if counters.len() != 30 {
        return Err(invalid("observer modifier counter count differs"));
    }
    Ok(Observer {
        side: parse_battle_side(required_block(items, b"combat_side_data")?)?,
        activities,
        leaders,
        damage,
        total_damage: super::decimal(items, b"total_damage")?,
        progress: super::decimal(items, b"progress")?,
        counters,
        snow: field(items, b"snow")?.map(super::boolean).transpose()?,
        victory: field(items, b"win")?.map(super::boolean).transpose()?,
    })
}
