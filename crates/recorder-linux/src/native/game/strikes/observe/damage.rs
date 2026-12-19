use super::{Game, Impact, Registers, Result};
pub(super) use crate::native::game::destruction::Inventory;
use crate::native::game::{
    BUILDING,
    air::{self, BuildingBody, PROVINCE_CONTROLLER, building_health},
    buildings::{OWNER, TEMPLATE, construction::Locations},
    destruction::WingInventory,
};
use engine_native::{cbuilding, cgame_state, cprovince::buildings, cstate};
use replay_data::rows::{NuclearBuildingDamage, NuclearWingLoss};

pub(super) struct Building {
    pointer: usize,
    stack: u64,
    owner: usize,
    template: usize,
    building_type: u32,
    level: i16,
    health: i64,
}

impl Building {
    pub(super) fn read(game: &Game, regs: &Registers) -> Result<Self> {
        let pointer = regs.rdi as usize;
        let body = BuildingBody::read(game, pointer)?;
        if body.pointer(0)? != game.site(BUILDING)? {
            return Err("native nuclear strike building type mismatch");
        }
        Ok(Self {
            pointer,
            stack: regs.rsp,
            owner: body.pointer(OWNER)?,
            template: body.pointer(TEMPLATE)?,
            building_type: body.field(cbuilding::TYPE_ID)?,
            level: body.field(cbuilding::LEVEL)?,
            health: building_health(&body)?,
        })
    }

    pub(super) fn finish(
        self,
        game: &Game,
        regs: &Registers,
        state: usize,
    ) -> Result<Option<NuclearBuildingDamage>> {
        let after = BuildingBody::read(game, self.pointer)?;
        if self.stack != regs.rsp
            || after.pointer(0)? != game.site(BUILDING)?
            || after.pointer(OWNER)? != self.owner
            || after.pointer(TEMPLATE)? != self.template
            || after.field::<u32>(cbuilding::TYPE_ID)? != self.building_type
            || after.field::<i16>(cbuilding::LEVEL)? != self.level
        {
            return Err("native nuclear strike building changed during damage");
        }
        let amount_raw = self
            .health
            .checked_sub(building_health(&after)?)
            .filter(|&damage| damage >= 0 && damage == regs.rax as i64)
            .ok_or("native nuclear strike damage does not match building health")?;
        if amount_raw == 0 {
            return Ok(None);
        }
        let map = Locations {
            states: game.array(state, cgame_state::STATES, 8)?,
            provinces: game.array(state, cgame_state::PROVINCES, 8)?,
        };
        let (location, state) = map.target(game, self.owner)?;
        let (province, locations, controller) =
            match location.flags & (buildings::PROVINCE_FLAG | buildings::STATE_FLAG) {
                buildings::PROVINCE_FLAG => {
                    (Some(location.location), map.provinces, PROVINCE_CONTROLLER)
                }
                buildings::STATE_FLAG => (None, map.states, cstate::CONTROLLER),
                _ => return Err("native nuclear strike building scope mismatch"),
            };
        let slot = locations
            .element(location.location, 8)
            .ok_or("native strike target missing")?;
        Ok(Some(NuclearBuildingDamage {
            state,
            province,
            controller: game.field(game.pointer(slot, 0)?, controller)?,
            building_type: self.building_type,
            amount_raw,
        }))
    }
}

impl Inventory {
    pub(super) fn losses(
        self,
        game: &Game,
        impact: &mut Impact,
        country: u32,
        wing: bool,
    ) -> Result<()> {
        let mut overflow = false;
        self.removals(game, |variant, loss| {
            let total = impact
                .equipment
                .entry((country, wing, variant))
                .or_default();
            if let Some(sum) = total.checked_add(loss) {
                *total = sum;
            } else {
                overflow = true;
            }
        })?;
        if overflow {
            return Err("native nuclear equipment loss overflow");
        }
        Ok(())
    }
}

pub(super) struct Wing {
    stack: u64,
    pointer: usize,
    manpower: i32,
    inventory: WingInventory,
}

impl Wing {
    pub(super) fn read(game: &Game, regs: &Registers) -> Result<Option<Self>> {
        if regs.rsi as u32 == 0 {
            return Ok(None);
        }
        let pointer = regs.rdi as usize;
        Ok(Some(Self {
            stack: regs.rsp,
            pointer,
            manpower: game.field(pointer, air::MANPOWER)?,
            inventory: WingInventory::read(game, pointer)?,
        }))
    }

    pub(super) fn finish(self, game: &Game, regs: &Registers, impact: &mut Impact) -> Result<()> {
        if regs.rsp != self.stack {
            return Err("native nuclear strike wing return mismatch");
        }
        let country = self.inventory.country;
        let inventory = self.inventory.finish(game)?;
        impact.row.wings.push(NuclearWingLoss {
            country,
            manpower_before: self.manpower.into(),
            manpower_after: game.field::<i32>(self.pointer, air::MANPOWER)?.into(),
        });
        inventory.losses(game, impact, country, true)
    }
}
