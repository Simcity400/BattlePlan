use super::{Context, Event, Update};
use crate::native::game::{air::AirLosses, naval::sources::NavalResults};
use engine_sites::{
    Rva,
    linux::{
        AIR_LOSS_AFTER, AIR_LOSS_BEFORE, HOURLY_AIR_END, HOURLY_COMBAT_END, NAVAL_RESULT_FINISH,
        NAVAL_RESULT_SELECT,
    },
};
use std::io;

#[derive(Default)]
pub(super) struct Combat {
    air: AirLosses,
    naval: NavalResults,
    stack: Option<u64>,
}

impl Combat {
    pub(super) fn begin(&mut self, context: &Context) {
        self.naval.begin(&context.game, context.state);
    }

    // The air and combat calls are separated by UI dispatch. Restore the
    // ordinary watches between them, and keep ownership resets armed throughout.
    pub(super) fn enter(
        &mut self,
        context: &Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        end: Rva,
    ) -> io::Result<()> {
        if regs.r12 != context.state as u64 || self.stack.replace(regs.rsp).is_some() {
            return Err(io::Error::other("unexpected native combat update entry"));
        }
        events[0].execute(&context.game, end)?;
        events[1].execute(&context.game, AIR_LOSS_BEFORE)?;
        events[2].execute(&context.game, NAVAL_RESULT_SELECT)
    }

    pub(super) fn hit(
        &mut self,
        context: &Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        match site {
            AIR_LOSS_BEFORE => {
                self.air.before(game, regs, context.state);
                events[1].execute(game, AIR_LOSS_AFTER)?;
            }
            AIR_LOSS_AFTER => {
                self.air.after(game, regs);
                events[1].execute(game, AIR_LOSS_BEFORE)?;
            }
            NAVAL_RESULT_SELECT => {
                self.naval.select(game, regs);
                if self.naval.pending() {
                    events[2].execute(game, NAVAL_RESULT_FINISH)?;
                }
            }
            NAVAL_RESULT_FINISH => {
                self.naval.finish(game, regs);
                events[2].execute(game, NAVAL_RESULT_SELECT)?;
            }
            HOURLY_AIR_END | HOURLY_COMBAT_END => {
                if self.stack.take() != Some(regs.rsp) || regs.r12 != context.state as u64 {
                    return Err(io::Error::other("unexpected native combat update return"));
                }
                if game.image.which(events[1].watch.address) != Some(AIR_LOSS_BEFORE) {
                    self.air.fail("native air loss observation did not finish");
                }
                if self.naval.pending() {
                    self.naval
                        .fail("native naval result observation did not finish");
                }
            }
            _ => return Err(io::Error::other("unexpected native combat update site")),
        }
        Ok(())
    }

    pub(super) fn publish(&mut self, context: &mut Context) {
        context.publish(Ok(Update::AirLosses(Box::new(std::mem::take(
            &mut self.air,
        )))));
        context.publish(Ok(Update::NavalResults(Box::new(std::mem::take(
            &mut self.naval,
        )))));
    }
}
