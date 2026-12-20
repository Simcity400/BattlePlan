use super::{CURRENT_GAME, Cause, Combat, Game, Inventory, Loss, Result};
use crate::native::game::{STATE, supply::occupation::GARRISON};
use engine_events::{equipment_destruction::garrison_owner, map_event_sites::RESISTANCE_STATE};
use engine_native::cstate;
use engine_occupation::cstate_garrison_data as garrison;
#[cfg(target_arch = "x86_64")]
use libc::user_regs_struct as Registers;

pub(super) struct Removal {
    stack: u64,
    garrison: usize,
    region: usize,
    controller: u32,
    inventory: Inventory,
}

#[cfg(target_arch = "x86_64")]
impl Removal {
    fn read(game: &Game, regs: &Registers, state: usize) -> Result<Self> {
        let garrison = regs.rdi as usize;
        let resistance = regs.rbx as usize;
        let region = game.pointer(resistance, RESISTANCE_STATE)?;
        game.check(region, STATE, "native garrison state type mismatch")?;
        game.check(garrison, GARRISON, "native garrison type mismatch")?;
        if regs.rdi != regs.r15
            || regs.rdx != regs.r14
            || region.checked_add(cstate::RESISTANCE) != Some(resistance)
            || game.pointer(garrison, garrison::STATE)? != region
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != state
        {
            return Err("native resistance garrison identity mismatch");
        }
        Ok(Self {
            stack: regs.rsp,
            garrison,
            region,
            controller: garrison_owner(game, garrison)?,
            inventory: Inventory::read(game, garrison, garrison::LOCAL_EQUIPMENT)?,
        })
    }

    fn finish(self, game: &Game, regs: &Registers, losses: &mut Vec<Loss>) -> Result<()> {
        if self.stack != regs.rsp
            || self.garrison != regs.r15 as usize
            || game.pointer(self.garrison, garrison::STATE)? != self.region
            || garrison_owner(game, self.garrison)? != self.controller
        {
            return Err("native garrison changed during resistance damage");
        }
        self.inventory.removals(game, |variant, amount| {
            losses.push(Loss::removal(
                self.controller,
                Cause::Garrison,
                variant,
                amount,
            ));
        })
    }
}

#[cfg(target_arch = "x86_64")]
impl Combat {
    pub(in crate::native) fn before_garrison(
        &mut self,
        game: &Game,
        regs: &Registers,
        state: usize,
    ) {
        self.garrison.begin(|| Removal::read(game, regs, state));
    }

    pub(in crate::native) fn after_garrison(&mut self, game: &Game, regs: &Registers) {
        self.garrison
            .end(|removal, losses| removal.finish(game, regs, losses));
    }
}
