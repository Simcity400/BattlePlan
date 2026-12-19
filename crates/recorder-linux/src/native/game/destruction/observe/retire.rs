use super::balances::{Balance, Return};
use super::{
    Action, Army, Cause, Disposition, Game, Observer, Registers, Result, Rva, fake_intel_division,
};
use engine_native::cunit;
use engine_sites::linux::{ARMY_WIPE_DELETED, DEFERRED_DELETED, destruction::*};
use std::collections::hash_map::Entry;

pub(super) struct Queued {
    pointer: usize,
    cause: Cause,
    hq: bool,
}

pub(super) struct Deletion {
    army: Army,
    cause: Cause,
    pub(super) disposition: Disposition,
}

fn queued_cause(caller: Option<Rva>) -> Cause {
    match caller {
        Some(OVERRUN_QUEUE) => Cause::DivisionOverrun,
        Some(EFFECT_QUEUE) => Cause::DivisionScripted,
        Some(
            VOLUNTEER_QUEUE | UPDATE_QUEUE | UPDATE_LAST_QUEUE | UNIT_QUEUE | TRANSFER_QUEUE
            | ARMY_QUEUE,
        ) => Cause::DivisionDeleted,
        _ => Cause::Unknown,
    }
}

fn direct_cause(caller: Option<Rva>) -> Cause {
    match caller {
        Some(ARMY_WIPE_DELETED) => Cause::DivisionDestroyed,
        Some(DELETE_UNIT_EFFECT | DELETE_UNITS_EFFECT | DESTROY_UNIT_EFFECT) => {
            Cause::DivisionScripted
        }
        Some(TEMPLATE_REMOVED | EXILE_TEMPLATE_REMOVED) => Cause::DivisionTemplateRemoved,
        Some(DISBAND) => Cause::DivisionDisbanded,
        Some(CAPITULATION) => Cause::DivisionCapitulation,
        Some(VOLUNTEER_CLEANUP | EXILE_CLEANUP | COUNTRY_RESET | DELETE_ALL | TRANSFER_ALL) => {
            Cause::DivisionDeleted
        }
        _ => Cause::Unknown,
    }
}

impl Observer {
    pub(super) fn retire(
        &mut self,
        game: &Game,
        state: usize,
        regs: &Registers,
        site: Rva,
    ) -> Result<()> {
        let pointer = regs.rsi as usize;
        if regs.rdi as usize != state || pointer == 0 {
            return Err("native division retirement receiver mismatch");
        }
        if game.field::<u32>(pointer, cunit::CLASS)? != 0 {
            return Ok(());
        }
        let caller = game.image.which(game.pointer(regs.rsp as usize, 0)?);
        let ignored = matches!(
            caller,
            Some(COUNTRY_READ | VOLUNTEER_READ | EXILE_READ | FAILED_CREATE | FAKE_QUEUE)
        ) || fake_intel_division(game, pointer)?;
        if site == QUEUE {
            if !ignored {
                self.queue(Army::read(game, pointer)?, caller)?;
            }
            return Ok(());
        }
        let deletion = if ignored {
            None
        } else {
            Some(self.deletion(Army::read(game, pointer)?, caller)?)
        };
        if self.deleting.insert(pointer, deletion).is_some() {
            return Err("native division deletion scopes overlap");
        }
        Ok(())
    }

    fn queue(&mut self, army: Army, caller: Option<Rva>) -> Result<()> {
        let cause = queued_cause(caller);
        let hq = caller == Some(HQ_QUEUE);
        match self.queued.entry(army.handle) {
            Entry::Occupied(mut entry) => {
                let previous = entry.get_mut();
                if previous.pointer != army.pointer {
                    return Err("native queued division changed address");
                }
                if previous.cause != cause {
                    previous.cause = Cause::Unknown;
                }
                previous.hq |= hq;
            }
            Entry::Vacant(entry) => {
                entry.insert(Queued {
                    pointer: army.pointer,
                    cause,
                    hq,
                });
            }
        }
        Ok(())
    }

    fn deletion(&mut self, army: Army, caller: Option<Rva>) -> Result<Deletion> {
        let queued = self.queued.remove(&army.handle);
        if queued
            .as_ref()
            .is_some_and(|pending| pending.pointer != army.pointer)
        {
            return Err("native queued division address mismatch");
        }
        let cause = match caller {
            Some(DEFERRED_DELETED) => {
                queued
                    .as_ref()
                    .ok_or("native deletion queue origin missing")?
                    .cause
            }
            None => queued
                .as_ref()
                .map_or(Cause::Unknown, |pending| pending.cause),
            _ => direct_cause(caller),
        };
        let disposition = if queued.is_some_and(|pending| pending.hq) {
            Disposition::HqTransferred
        } else if caller == Some(MERGE_DELETE) {
            let Some(super::Pending {
                action: Action::Merge(merge),
                ..
            }) = &mut self.pending
            else {
                return Err("native merge deletion outside a merge");
            };
            merge.retire(army)?;
            Disposition::Merged
        } else {
            Disposition::Loss
        };
        Ok(Deletion {
            army,
            cause,
            disposition,
        })
    }

    pub(super) fn return_equipment(
        &mut self,
        game: &Game,
        regs: &Registers,
        hq: bool,
    ) -> Result<Action> {
        let army = Army::from_pool(game, regs.rsi as usize)?;
        let source = if hq {
            if fake_intel_division(game, army.pointer)? {
                return Ok(Action::Skip);
            }
            army
        } else {
            let Some(deletion) = self
                .deleting
                .get_mut(&army.pointer)
                .ok_or("native equipment return outside a deletion")?
            else {
                return Ok(Action::Skip);
            };
            if deletion.army.handle != army.handle {
                return Err("native returned division handle changed");
            }
            if deletion.disposition == Disposition::Loss {
                deletion.disposition = Disposition::Returned;
            }
            deletion.army
        };
        let credit = Return::read(game, source, regs.rdi as usize, &self.credits)?;
        Ok(Action::Return(credit))
    }

    pub(super) fn free(&mut self, game: &Game, pointer: usize) -> Result<()> {
        let deletion = match self.deleting.remove(&pointer) {
            Some(None) => return Ok(()),
            Some(Some(deletion)) => deletion,
            None if fake_intel_division(game, pointer)? => return Ok(()),
            None => self.deletion(Army::read(game, pointer)?, None)?,
        };
        let Deletion {
            army,
            cause,
            disposition,
        } = deletion;
        if Army::handle(game, pointer)? != army.handle {
            return Err("native division changed before retirement");
        }
        self.queued.remove(&army.handle);
        self.batch.deletions.push(army.witness(disposition, cause));
        let balance = if let Some(credit) = self.credits.remove(&army.handle) {
            let bookkeeping = credit.bookkeeping;
            let mut net = credit.balance(army)?;
            if !bookkeeping && disposition == Disposition::Loss {
                net.add(Balance::division(game, army)?);
            }
            net
        } else {
            match disposition {
                Disposition::Loss => Balance::division(game, army)?,
                Disposition::Merged => return Ok(()),
                _ => return Err("native division equipment return credit missing"),
            }
        };
        balance.emit(army.country, cause, &mut self.batch.losses)
    }
}
