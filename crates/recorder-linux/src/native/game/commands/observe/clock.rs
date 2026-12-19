use super::super::{Context, Result, Update};

use engine_sites::{
    Rva,
    linux::{EXECUTE_BATCHED_COMMAND, EXECUTE_IMMEDIATE_COMMAND, PEACE_FINALIZER, clock::*},
};
use libc::user_regs_struct as Registers;

fn accept(context: &mut Context, regs: &Registers, site: Rva) -> Result<Update> {
    let command = match site {
        EXECUTE_BATCHED_COMMAND if regs.r14 == context.session as u64 => {
            context.game.pointer(regs.r15 as usize, regs.r12 as usize)?
        }
        EXECUTE_IMMEDIATE_COMMAND if regs.r12 == context.session as u64 => regs.r14 as usize,
        _ => return Err("unexpected native command dispatch"),
    };
    context.accept(command)
}

pub(super) fn read(context: &mut Context, regs: &Registers, site: Rva) -> Result<Update> {
    match site {
        EXECUTE_BATCHED_COMMAND | EXECUTE_IMMEDIATE_COMMAND => accept(context, regs, site),
        BATCHED_RETURN | IMMEDIATE_RETURN => {
            let session = if site == BATCHED_RETURN {
                regs.r14
            } else {
                regs.r12
            };
            if session != context.session as u64 || context.executing()? {
                return Err("unexpected native command return");
            }
            context.executed()
        }
        PEACE_FINALIZER => Ok(Update::Settlement(context.settlement(regs.rbx as usize))),
        SPEED_SET if regs.rdi == context.state as u64 => context.mode().map(Update::Mode),
        _ => {
            let idler = match site {
                PAUSE_SET | PAUSE_MESSAGE => regs.rdi,
                PAUSE_BEFORE_SPEED | PAUSE_AFTER_SPEED => regs.r13,
                PAUSE_TOGGLE | PAUSE_FORCED | PAUSE_RELEASED => regs.r12,
                PAUSE_LOCAL_TOGGLE | PAUSE_REFRESH => regs.rbx,
                PAUSE_UPDATE | PAUSE_BEFORE_WINDOW | PAUSE_KIND_TOGGLE => regs.r15,
                _ => return Err("unexpected native clock update"),
            };
            if idler != context.idler as u64 {
                return Err("native pause controller changed");
            }
            context.mode().map(Update::Mode)
        }
    }
}
