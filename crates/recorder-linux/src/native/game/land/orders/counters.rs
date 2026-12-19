use super::{
    ARMY_LEADER, CONTROLLER_AREA, Game, Recorded::Value, Result, Rva, TableRows, ctheatre,
    cunit_leader, group,
};
use crate::native::game::{
    Block, CURRENT_DATE, CURRENT_GAME, DATE,
    equipment::{EQUIPMENT_TYPE, entries},
    land::{DIVISION_TEMPLATE, movement::ADJUSTER, template},
};
use engine_native::{
    cequipment_variant::pool, cgame_state, cprovince, creference_registry,
    csub_unit_definition as stats,
};
use engine_native_land::template_hq_context as hq;
use engine_native_parts::ccontroller_area as area;
use replay_data::rows::{
    CommanderAttackStats, CommanderMovementStats, HqDeployment, HqEquipment, HqRequirement,
    OrdersGroupCounterInputRow, TemplateHqContext, TheatreAreaRow, Witnessed,
};
use std::{collections::HashMap, sync::Arc};

const HOLDER: Rva = Rva(0x4494538);
const HOLDER_PERSISTENT: Rva = Rva(0x4494598);
const REQUIREMENTS: Rva = Rva(0x43a4bd8);
const NULL_EQUIPMENT: Rva = Rva(0x43a20c0);
const DEPLOYED: usize = 0x199;
const QUEUED: usize = 0x19a;
const COOLDOWN_TYPE: usize = 0xd84;
const COOLDOWN_END: usize = 0xda0;
const FORMATION_REFERENCE: usize = 0xf48;
const DEPLOY_DAYS: (Rva, Rva) = (Rva(0x45b0b58), Rva(0x445e168));
const DEPLOY_MINIMUM: (Rva, Rva) = (Rva(0x45b0b68), Rva(0x445e1a0));
const REFERENCE_MANPOWER: (Rva, Rva) = (Rva(0x45b0ba8), Rva(0x445e280));
const MANPOWER_EXPONENT: (Rva, Rva) = (Rva(0x45b0bb8), Rva(0x445e2b8));

pub(super) fn theatre_areas(game: &Game, theatres: &[(u64, usize)]) -> Result<TableRows> {
    if theatres.is_empty() {
        return Ok(TableRows::TheatreAreas(Vec::new()));
    }
    let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
    let provinces = game.slots(state, cgame_state::PROVINCES)?;
    let mut identities = HashMap::new();
    let mut province_id = |pointer| {
        if let Some(&id) = identities.get(&pointer) {
            return Ok(id);
        }
        let id = game.field::<u32>(pointer, cprovince::ID)?;
        if id == 0 || provinces.get(id as usize) != Some(&pointer) {
            return Err("native theatre area province mismatch");
        }
        game.check(
            pointer,
            crate::native::game::PROVINCE,
            "native theatre area province type mismatch",
        )?;
        identities.insert(pointer, id);
        Ok(id)
    };
    let mut rows = Vec::new();
    for &(theatre, pointer) in theatres {
        for (ordinal, area) in game
            .pointers(pointer, ctheatre::CONTROLLER_AREA_DATA)?
            .into_iter()
            .enumerate()
        {
            game.check(
                area,
                CONTROLLER_AREA,
                "native theatre controller area type mismatch",
            )?;
            let representative = game.pointer(area, area::REPRESENTATIVE_PROVINCE)?;
            rows.push(TheatreAreaRow {
                theatre,
                ordinal: ordinal as u32,
                representative: (representative != 0)
                    .then(|| province_id(representative))
                    .transpose()?,
                provinces: game
                    .pointers(area, area::PROVINCE_DATA)?
                    .into_iter()
                    .map(&mut province_id)
                    .collect::<Result<_>>()?,
            });
        }
    }
    rows.sort_unstable_by_key(|row| (row.theatre, row.ordinal));
    Ok(TableRows::TheatreAreas(rows))
}

pub(super) fn groups(game: &Game, roots: &[group::Root]) -> Result<TableRows> {
    let mut rows = Vec::with_capacity(roots.len());
    for root in roots {
        let body = Block::<{ group::INVASION_SOURCE_DISTANCE + 4 }>::read(game, root.pointer)?;
        let leader = body.pointer(group::LEADER)?;
        let (attack, movement) = match leader {
            0 => (Some(None), Some(None)),
            _ => match commander(game, leader) {
                Ok((attack, movement)) => (Some(Some(attack)), Some(Some(movement))),
                Err(_) => (None, None),
            },
        };
        rows.push(OrdersGroupCounterInputRow {
            group: root.handle,
            withdrawing: body.field(group::WITHDRAWING)?,
            hq_distance: Value(Some(body.field(group::HQ_DISTANCE)?)),
            hq_nearest_front: Value(Some(body.field(group::HQ_NEAREST_FRONT)?)),
            leader_enroute_days: Value(enroute_days(game, leader).ok()),
            border_war_presence: Value(Some(u8::from(body.pointer(group::BORDER_WAR)? != 0))),
            invasion_source_distance: Value(Some(body.field(group::INVASION_SOURCE_DISTANCE)?)),
            template_context: Value(headquarters(game, *root).ok().map(Arc::new)),
            attack: Value(Witnessed(None)),
            commander_attack: Value(attack),
            commander_movement: Value(movement),
        });
    }
    rows.sort_unstable_by_key(|row| row.group);
    Ok(TableRows::OrdersGroupCounterInputs(rows))
}

fn enroute_days(game: &Game, leader: usize) -> Result<i32> {
    if leader == 0 {
        return Ok(0);
    }
    let handle = game.reference(leader, ARMY_LEADER, cunit_leader::REFERENCE_TYPE)?;
    if creference_registry::resolve_linux(game, &game.image, handle)? != Some(leader) {
        return Err("native commander registry mismatch");
    }
    let mut days = cooldown_days(game, leader)?;
    let formation = game.field(leader, FORMATION_REFERENCE)?;
    if let Some(pointer) = creference_registry::resolve_linux(game, &game.image, formation)? {
        if game.orders_group(pointer)? != formation {
            return Err("native commander formation mismatch");
        }
        if game.field::<u8>(pointer, QUEUED)? != 0 {
            days = days.wrapping_add(deployment_days(game, pointer)?);
        }
    }
    Ok(days)
}

fn deployment_days(game: &Game, formation: usize) -> Result<i32> {
    let target = game.field(formation, hq::TARGET)?;
    let manpower = match creference_registry::resolve_linux(game, &game.image, target)? {
        Some(pointer) => {
            if game.reference(pointer, DIVISION_TEMPLATE, template::REFERENCE_TYPE)? != target {
                return Err("native headquarters template identity mismatch");
            }
            game.field(pointer, template::TOTAL_MANPOWER)?
        }
        None => 0,
    };
    let invalid = "native headquarters deployment define mismatch";
    group::hq_deployment_days(
        manpower,
        game.scalar_define(DEPLOY_DAYS.0, DEPLOY_DAYS.1)
            .ok_or(invalid)?,
        game.scalar_define(DEPLOY_MINIMUM.0, DEPLOY_MINIMUM.1)
            .ok_or(invalid)?,
        || {
            game.scalar_define(REFERENCE_MANPOWER.0, REFERENCE_MANPOWER.1)
                .ok_or(invalid)
        },
        || {
            game.scalar_define(MANPOWER_EXPONENT.0, MANPOWER_EXPONENT.1)
                .ok_or(invalid)
        },
    )
}

fn cooldown_days(game: &Game, leader: usize) -> Result<i32> {
    if game.field::<i32>(leader, COOLDOWN_TYPE)? == 0 {
        return Ok(0);
    }
    let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
    let date = |pointer: usize| {
        game.check(pointer, DATE, "native commander cooldown date mismatch")?;
        game.field::<i32>(pointer, 8)
    };
    let end = date(leader + COOLDOWN_END)?;
    let now = date(state + CURRENT_DATE)?;
    Ok(end.wrapping_add(23_i32.wrapping_sub(now)) / 24)
}

fn commander(
    game: &Game,
    pointer: usize,
) -> Result<(CommanderAttackStats, CommanderMovementStats)> {
    let leader = game.reference(pointer, ARMY_LEADER, cunit_leader::REFERENCE_TYPE)?;
    let terrain = game.array(pointer, 0x238, stats::UNIT_ADJUSTER_STRIDE)?;
    let expected = game.site(ADJUSTER)?;
    let entries = entries::<{ stats::UNIT_ADJUSTER_STRIDE }, _>(game, terrain, |entry| {
        if entry.pointer(0)? != expected {
            return Err("native leader terrain adjuster mismatch");
        }
        Ok((
            entry.field::<i64>(stats::UNIT_ADJUSTER_ATTACK)?,
            entry.field::<i64>(stats::UNIT_ADJUSTER_MOVEMENT)?,
        ))
    })?;
    let (attack, movement) = entries.into_iter().unzip();
    let scalar = |offset| {
        game.check(
            pointer + offset,
            ADJUSTER,
            "native leader attack adjuster mismatch",
        )?;
        game.field(pointer + offset, stats::UNIT_ADJUSTER_ATTACK)
    };
    Ok((
        CommanderAttackStats {
            leader,
            terrain: attack,
            fort: scalar(0xea8)?,
            river: scalar(0xed0)?,
            snow: scalar(0xf20)?,
            night: scalar(0x250)?,
        },
        CommanderMovementStats { terrain: movement },
    ))
}

fn headquarters(game: &Game, root: group::Root) -> Result<TemplateHqContext> {
    let mut context = TemplateHqContext {
        target: game.field(root.pointer, hq::TARGET)?,
        deployed: game.field(root.pointer, DEPLOYED)?,
        queued: game.field(root.pointer, QUEUED)?,
        deployment: None,
        equipment: Vec::new(),
        required: Vec::new(),
    };
    let holder = game.pointer(root.pointer, hq::HOLDER)?;
    if holder == 0 {
        return Ok(context);
    }
    let record = Block::<0x98>::read(game, holder)?;
    if record.pointer(0)? != game.site(HOLDER)?
        || record.pointer(0x18)? != game.site(HOLDER_PERSISTENT)?
        || record.field::<u32>(hq::OWNER)? != root.country
        || record.pointer(0x68)? != game.site(REQUIREMENTS)?
    {
        return Err("native headquarters deployment holder identity mismatch");
    }
    context.deployment = Some(HqDeployment {
        country: root.country,
        priority: record.field(8)?,
        allow_zero: record.field(0x28 + pool::ALLOW_ZERO)?,
        assembled_manpower: record.field(0x88)?,
        requested_manpower: record.field(0x8c)?,
        order: record.field(0x90)?,
        requisitioned: record.field(hq::REQUISITIONED)?,
    });
    game.inventory(holder + 0x28, |_, variant, amount| {
        context.equipment.push(HqEquipment { variant, amount })
    })?;
    context.required = entries::<16, _>(game, game.array(holder, 0x70, 16)?, |entry| {
        let definition = entry.pointer(0)?;
        let class = game.pointer(definition, 0)?;
        if class != game.site(EQUIPMENT_TYPE)? && class != game.site(NULL_EQUIPMENT)? {
            return Err("native headquarters equipment type mismatch");
        }
        Ok(HqRequirement {
            token: game.field(definition, 8)?,
            amount: entry.field(8)?,
        })
    })?;
    Ok(context)
}
