mod balances;
mod retire;

use super::{Cause, DivisionEquipmentDeletionRow, Game, Inventory, Loss, Result, Supplemental};
use balances::{Credit, Merge, Reserve, Return};
use engine_events::equipment_destruction::{
    army_expeditionary_owner, army_owner, fake_intel_division,
};
use engine_native::carmy;
use engine_sites::{Rva, linux::destruction as sites};
use libc::user_regs_struct as Registers;
use replay_data::rows::DivisionDeletionDisposition as Disposition;
use std::collections::HashMap;

const RESETTING: usize = 0xa5a;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Army {
    pointer: usize,
    handle: u64,
    country: u32,
    expeditionary: u32,
}

impl Army {
    fn handle(game: &Game, pointer: usize) -> Result<u64> {
        let (handle, class) = game.unit(pointer)?;
        if class != 0 {
            return Err("native equipment source is not a division");
        }
        Ok(handle)
    }

    fn read(game: &Game, pointer: usize) -> Result<Self> {
        Ok(Self {
            pointer,
            handle: Self::handle(game, pointer)?,
            country: army_owner(game, pointer)?,
            expeditionary: army_expeditionary_owner(game, pointer)?,
        })
    }

    fn from_pool(game: &Game, pool: usize) -> Result<Self> {
        let pointer = pool
            .checked_sub(carmy::EQUIPMENT_POOL)
            .ok_or("native division equipment pool underflow")?;
        Self::read(game, pointer)
    }

    fn witness(self, disposition: Disposition, cause: Cause) -> DivisionEquipmentDeletionRow {
        DivisionEquipmentDeletionRow {
            division_handle: self.handle,
            country: self.country,
            expeditionary_owner: self.expeditionary,
            disposition,
            cause: (disposition == Disposition::Loss).then_some(cause),
        }
    }
}

#[derive(Default)]
pub(in crate::native::game) struct Observer {
    batch: Supplemental,
    pending: Option<Pending>,
    queued: HashMap<u64, retire::Queued>,
    deleting: HashMap<usize, Option<retire::Deletion>>,
    credits: HashMap<u64, Credit>,
}

struct Pending {
    stack: u64,
    end: Rva,
    action: Action,
}

enum Action {
    Skip,
    Measure {
        source: Source,
        cause: Cause,
        before: Inventory,
    },
    Transfer(DivisionEquipmentDeletionRow),
    Return(Return),
    Merge(Merge),
}

enum Source {
    Army(Army),
    Reserve(Reserve),
}

impl Source {
    fn verify(&self, game: &Game) -> Result<u32> {
        match *self {
            Self::Army(army) if Army::read(game, army.pointer)? == army => Ok(army.country),
            Self::Reserve(reserve) if Reserve::read(game, reserve.pool)? == reserve => {
                Ok(reserve.country)
            }
            _ => Err("native equipment source changed"),
        }
    }
}

impl Observer {
    pub(in crate::native::game) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &Registers,
        site: Rva,
    ) {
        if let Err(reason) = self.observe(game, state, regs, site) {
            self.batch.fail(reason);
        }
    }

    pub(in crate::native::game) fn finish(&mut self) -> Supplemental {
        if self.pending.take().is_some() || !self.deleting.is_empty() {
            self.batch
                .fail("native equipment observation did not settle before the hour ended");
            self.deleting.clear();
        }
        std::mem::take(&mut self.batch)
    }

    fn observe(&mut self, game: &Game, state: usize, regs: &Registers, site: Rva) -> Result<()> {
        use sites::*;
        match game.field::<u8>(state, RESETTING)? {
            0 => {}
            1 => return Ok(()),
            _ => return Err("native equipment observation reset flag invalid"),
        }
        let pool = regs.rdi as usize;
        let (end, action) = match site {
            DELETE | QUEUE => return self.retire(game, state, regs, site),
            FREE => return self.free(game, regs.rdi as usize),
            STOCKPILE_SCALE => {
                let reserve = Reserve::read(game, pool)?;
                (
                    STOCKPILE_SCALED,
                    Action::Measure {
                        source: Source::Reserve(reserve),
                        cause: Cause::ScriptedStockpileFraction,
                        before: Inventory::read(game, pool, 0)?,
                    },
                )
            }
            DIVISION_SCALE => (
                DIVISION_SCALED,
                self.measure(game, pool, Cause::ScriptedEquipmentFraction)?,
            ),
            IMMEDIATE_DAMAGE => (
                IMMEDIATE_DAMAGED,
                if regs.rsi == 0 {
                    Action::Skip
                } else {
                    let inventory = (regs.rdi as usize)
                        .checked_add(carmy::EQUIPMENT_POOL)
                        .ok_or("native immediate damage pool overflow")?;
                    self.measure(game, inventory, Cause::Immediate)?
                },
            ),
            VOLUNTEER_SCALE => (
                VOLUNTEER_SCALED,
                self.measure(game, pool, Cause::VolunteerReturnEquipment)?,
            ),
            ESCAPE_SCALE => (
                ESCAPE_SCALED,
                self.measure(game, pool, Cause::CapitulationEscapeEquipment)?,
            ),
            EXILE_SCALE => (
                EXILE_ROUNDED,
                self.measure(game, pool, Cause::ExileEquipment)?,
            ),
            VOLUNTEER_TRANSFER => (
                VOLUNTEER_TRANSFERRED,
                Self::transfer(game, regs, Disposition::VolunteerTransferred)?,
            ),
            EXILE_TRANSFER => (
                EXILE_TRANSFERRED,
                Self::transfer(game, regs, Disposition::ExileTransferred)?,
            ),
            RETURN | HQ_RETURN => {
                let end = if site == RETURN {
                    RETURNED
                } else {
                    HQ_RETURNED
                };
                (end, self.return_equipment(game, regs, site == HQ_RETURN)?)
            }
            MERGE_GROUP | MERGE_SINGLE => {
                let end = if site == MERGE_GROUP {
                    MERGED_GROUP
                } else {
                    MERGED_SINGLE
                };
                (
                    end,
                    Action::Merge(Merge::read(game, state, regs.rdi as usize, &self.credits)?),
                )
            }
            _ => return self.complete(game, regs, site),
        };
        if self.pending.is_some() {
            return Err("native equipment pool observations overlap");
        }
        self.pending = Some(Pending {
            stack: regs.rsp,
            end,
            action,
        });
        Ok(())
    }

    fn measure(&self, game: &Game, pool: usize, cause: Cause) -> Result<Action> {
        let army = Army::from_pool(game, pool)?;
        if self
            .credits
            .get(&army.handle)
            .is_some_and(|credit| credit.bookkeeping)
            || self.deleting.get(&army.pointer).is_some_and(|entry| {
                entry
                    .as_ref()
                    .is_none_or(|deletion| deletion.disposition != Disposition::Loss)
            })
        {
            return Ok(Action::Skip);
        }
        Ok(Action::Measure {
            source: Source::Army(army),
            cause,
            before: Inventory::read(game, pool, 0)?,
        })
    }

    fn transfer(game: &Game, regs: &Registers, disposition: Disposition) -> Result<Action> {
        let army = Army::read(game, regs.rsi as usize)?;
        if fake_intel_division(game, army.pointer)? {
            return Ok(Action::Skip);
        }
        Ok(Action::Transfer(army.witness(disposition, Cause::Unknown)))
    }

    fn complete(&mut self, game: &Game, regs: &Registers, site: Rva) -> Result<()> {
        let pending = self
            .pending
            .take()
            .filter(|start| start.end == site && start.stack == regs.rsp)
            .ok_or("native equipment writer return mismatch")?;
        match pending.action {
            Action::Skip => Ok(()),
            Action::Measure {
                source,
                cause,
                before,
            } => {
                let country = source.verify(game)?;
                before.removals(game, |variant, amount| {
                    self.batch
                        .losses
                        .push(Loss::removal(country, cause, variant, amount));
                })
            }
            Action::Transfer(row) => {
                if regs.rax as u8 != 0 {
                    self.batch.deletions.push(row);
                }
                Ok(())
            }
            Action::Return(credit) => credit.finish(game, &mut self.credits),
            Action::Merge(merge) => merge.finish(game, &mut self.credits, &mut self.batch.losses),
        }
    }
}
