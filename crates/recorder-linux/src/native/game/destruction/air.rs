use super::{Cause, Combat, FIXED_POINT_SCALE, Game, Inventory, Loss, Measurements, Result};
use crate::native::game::{Block, air};
#[cfg(target_arch = "x86_64")]
use engine_sites::linux::{AIR_EQUIPMENT_RETURNS, AIR_LOSS_OWN_RETURN, CAS_HISTORY_RETURN};
#[cfg(target_arch = "x86_64")]
use libc::user_regs_struct as Registers;

pub(in crate::native::game) struct WingInventory {
    pointer: usize,
    id: u64,
    pub(in crate::native::game) country: u32,
    inventory: Inventory,
}

fn wing_id(game: &Game, pointer: usize) -> Result<u64> {
    let body = Block::<{ air::WING_POOL + 8 }>::read(game, pointer)?;
    game.wing_id(&body, body.pointer(air::WING_POOL)?)
}

impl WingInventory {
    pub(in crate::native::game) fn read(game: &Game, pointer: usize) -> Result<Self> {
        Ok(Self {
            pointer,
            id: wing_id(game, pointer)?,
            country: game.wing_country(pointer)?,
            inventory: Inventory::read(game, pointer, air::EQUIPMENT_POOL)?,
        })
    }

    pub(in crate::native::game) fn finish(self, game: &Game) -> Result<Inventory> {
        if wing_id(game, self.pointer)? != self.id
            || game.wing_country(self.pointer)? != self.country
        {
            return Err("native wing changed during equipment removal");
        }
        Ok(self.inventory)
    }
}

pub(super) struct Removal {
    stack: u64,
    caller: usize,
    cause: Cause,
    wing: Option<WingInventory>,
}

#[cfg(target_arch = "x86_64")]
impl Removal {
    fn read(game: &Game, regs: &Registers) -> Result<Self> {
        let caller = game.pointer(regs.rsp as usize, 0)?;
        let key = game.image.which(caller);
        let cause = match AIR_EQUIPMENT_RETURNS
            .iter()
            .position(|&site| Some(site) == key)
        {
            Some(0) => Cause::AirRaid,
            Some(1) => Cause::AirNavalAa,
            Some(2..=5) => Cause::AirMissionAa,
            Some(6) => Cause::AirAccident,
            Some(8) => Cause::AirLandCombatCas,
            Some(9) => Cause::AirNuclear,
            Some(10 | 11) => Cause::AirStrategic,
            _ => Cause::Unknown,
        };
        let separate = matches!(cause, Cause::AirLandCombatCas | Cause::AirNuclear);
        let wing = (regs.rsi as u32 != 0 && !separate)
            .then(|| WingInventory::read(game, regs.rdi as usize))
            .transpose()?;
        Ok(Self {
            stack: regs.rsp,
            caller,
            cause,
            wing,
        })
    }

    fn finish(self, game: &Game, regs: &Registers, losses: &mut Vec<Loss>) -> Result<()> {
        if regs.rsp != self.stack || game.pointer(regs.rsp as usize, 0)? != self.caller {
            return Err("native wing equipment return mismatch");
        }
        if let Some(wing) = self.wing {
            let country = wing.country;
            wing.finish(game)?.removals(game, |variant, amount| {
                losses.push(Loss::removal(country, self.cause, variant, amount));
            })?;
        }
        Ok(())
    }
}

#[cfg(target_arch = "x86_64")]
impl Combat {
    pub(in crate::native) fn before_air(&mut self, game: &Game, regs: &Registers) {
        self.air.begin(|| Removal::read(game, regs));
    }

    pub(in crate::native) fn after_air(&mut self, game: &Game, regs: &Registers) {
        self.air
            .end(|removal, losses| removal.finish(game, regs, losses));
    }

    pub(in crate::native) fn cas(&mut self, game: &Game, regs: &Registers) {
        if self.air.failure.is_none()
            && let Err(reason) = self.air.cas(game, regs)
        {
            self.air.fail(reason);
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Measurements<Removal> {
    fn cas(&mut self, game: &Game, regs: &Registers) -> Result<()> {
        const CAS_CAUSE: u32 = 2;
        const SAVED_COUNTRY: usize = 0x28;
        const SAVED_WING: usize = 0x18;
        const CAS_WING: usize = 0x98;
        const CAS_POOL: usize = 0x88;
        let frame = regs.rbp as usize;
        if game.image.which(game.pointer(frame, 8)?) != Some(AIR_LOSS_OWN_RETURN) {
            return Ok(());
        }
        let dispatch = game.pointer(frame, 0)?;
        if game.image.which(game.pointer(dispatch, 8)?) != Some(CAS_HISTORY_RETURN) {
            return Ok(());
        }
        let parent = game.pointer(dispatch, 0)?;
        let wing = game.pointer(
            parent
                .checked_sub(CAS_WING)
                .ok_or("invalid native CAS frame")?,
            0,
        )?;
        let saved = frame
            .checked_sub(SAVED_COUNTRY)
            .ok_or("invalid native air history frame")?;
        let owner = game.wing_country(wing)?;
        wing_id(game, wing)?;
        if game.field::<u32>(frame, 0x10)? != CAS_CAUSE
            || game.pointer(saved, SAVED_COUNTRY - SAVED_WING)? != wing
            || game.field::<u32>(game.pointer(saved, 0)?, 0)? != owner
            || regs.rbx as i64 != i64::from(regs.r15 as i32) * FIXED_POINT_SCALE
        {
            return Err("native CAS loss dispatch mismatch");
        }
        let pool = parent
            .checked_sub(CAS_POOL)
            .ok_or("invalid native CAS inventory")?;
        game.inventory(pool, |_, variant, amount| {
            if amount != 0 {
                self.losses.push(Loss::removal(
                    owner,
                    Cause::AirLandCombatCas,
                    variant,
                    amount,
                ));
            }
        })
    }
}
