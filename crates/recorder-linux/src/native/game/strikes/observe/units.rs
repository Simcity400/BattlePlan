use super::{Game, Impact, Part, Registers, Result, damage::Inventory};
use crate::native::game::{PROVINCE, land::MANPOWER};
use engine_events::{
    equipment_destruction::army_owner,
    nuclear_strike_sites::{ARMY_CLASS, RAILWAY_GUN_CLASS, SKIPPED_CLASS, Unit},
};
use engine_native::{carmy, cunit, manpower_value_entry};
use engine_native_parts::crailway_gun;
use replay_data::rows::NuclearUnitDamage;
use std::collections::HashMap;

const OCCUPANTS: usize = 0x100;

pub(super) struct Units {
    province: usize,
    stack: u64,
    before: HashMap<u64, Occupant>,
}

struct Occupant {
    pointer: usize,
    values: Unit,
    inventory: Option<Result<Inventory>>,
}

fn unit(game: &Game, pointer: usize, province: usize) -> Result<Option<Unit>> {
    let (handle, class) = game.unit(pointer)?;
    if class == SKIPPED_CLASS {
        return Ok(None);
    }
    if game.pointer(pointer, cunit::LOCATION)? != province {
        return Err("native nuclear strike unit is outside the target province");
    }
    let mut values = Unit {
        handle,
        class,
        ..Default::default()
    };
    match class {
        ARMY_CLASS => {
            values.owner = army_owner(game, pointer)?;
            values.strength = game.field(pointer, carmy::STRENGTH)?;
            values.organisation = Some(game.field(pointer, carmy::ORGANISATION)?);
            if game.pointer(pointer, carmy::MANPOWER_VALUES)? != game.site(MANPOWER)? {
                return Err("native nuclear strike division manpower mismatch");
            }
            let entries =
                game.array(pointer, carmy::MANPOWER_DATA, manpower_value_entry::STRIDE)?;
            manpower_value_entry::visit_array(
                game,
                entries,
                entries.count as usize,
                |_, _, amount| {
                    values.manpower += i64::from(amount);
                    Ok(())
                },
            )?;
        }
        RAILWAY_GUN_CLASS => {
            values.owner = game.field(pointer, cunit::ROSTER_OWNER)?;
            values.strength = game.field(pointer, crailway_gun::CURRENT_STRENGTH)?;
            values.manpower = game.field::<i32>(pointer, crailway_gun::MANPOWER)?.into();
        }
        _ => return Err("unsupported native nuclear strike unit class"),
    }
    Ok(Some(values))
}

impl Units {
    pub(super) fn read(game: &Game, regs: &Registers) -> Result<Self> {
        let province = regs.rsi as usize;
        game.check(province, PROVINCE, "native strike unit province mismatch")?;
        let mut before = HashMap::new();
        for pointer in game.pointers(province, OCCUPANTS)? {
            let Some(values) = unit(game, pointer, province)? else {
                continue;
            };
            let inventory = (values.class == ARMY_CLASS)
                .then(|| Inventory::read(game, pointer, carmy::EQUIPMENT_POOL));
            let occupant = Occupant {
                pointer,
                values,
                inventory,
            };
            if before.insert(values.handle, occupant).is_some() {
                return Err("native nuclear strike duplicate unit handle");
            }
        }
        Ok(Self {
            province,
            stack: regs.rsp,
            before,
        })
    }

    pub(super) fn finish(
        mut self,
        game: &Game,
        regs: &Registers,
        impact: &mut Impact,
    ) -> Result<()> {
        if self.stack != regs.rsp {
            return Err("native nuclear strike unit damage return mismatch");
        }
        for pointer in game.pointers(self.province, OCCUPANTS)? {
            let Some(after) = unit(game, pointer, self.province)? else {
                continue;
            };
            let occupant = self
                .before
                .remove(&after.handle)
                .ok_or("native nuclear strike unit missing on entry")?;
            let before = occupant.values;
            if occupant.pointer != pointer
                || after.class != before.class
                || after.owner != before.owner
            {
                return Err("native nuclear strike unit identity changed");
            }
            impact.row.units.push(NuclearUnitDamage {
                handle: before.handle,
                class: before.class,
                owner: before.owner,
                strength_before: before.strength,
                strength_after: after.strength,
                organisation_before: before.organisation,
                organisation_after: after.organisation,
                manpower_before: before.manpower,
                manpower_after: after.manpower,
            });
            if let Some(inventory) = occupant.inventory
                && let Err(reason) =
                    inventory.and_then(|pool| pool.losses(game, impact, before.owner, false))
            {
                impact.refuse(Part::Equipment, reason)?;
            }
        }
        if !self.before.is_empty() {
            return Err("native nuclear strike unit missing on return");
        }
        Ok(())
    }
}
