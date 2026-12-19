use super::{
    Change, Choice, DELAYED, DELAYED_EVENT, Game, Identity, PENDING, Result, Rva, World, registry,
};
use crate::native::game::CURRENT_DATE;
use engine_native_memory::cpdx_array::COUNT;
use engine_sites::linux::registries::*;
use libc::user_regs_struct as Registers;

const REGISTERED_INSTANCE: usize = 0x2c;
const REGISTERED_DEFINITION: usize = 0x40;
const SCHEDULED_TIMER: usize = 0x30;

fn local(regs: &Registers, distance: usize) -> Result<usize> {
    (regs.rbp as usize)
        .checked_sub(distance)
        .ok_or("native event registry frame invalid")
}

fn posted(game: &Game, state: usize, regs: &Registers) -> Result<registry::Pending> {
    let array = game.array(state, PENDING, registry::PENDING_STRIDE)?;
    let last = array
        .count
        .checked_sub(1)
        .ok_or("empty native pending append")?;
    let row = registry::pending_at(game, array, last)?;
    if state.checked_add(PENDING) != Some(regs.rbx as usize)
        || row.instance != game.field::<u32>(local(regs, REGISTERED_INSTANCE)?, 0)?
        || row.definition != game.pointer(local(regs, REGISTERED_DEFINITION)?, 0)?
    {
        return Err("native pending append identity differs");
    }
    Ok(row)
}

fn removed(game: &Game, state: usize, regs: &Registers, site: Rva) -> Result<u32> {
    let (owner, data) = match site {
        PENDING_BY_INSTANCE => (regs.r15, regs.r13),
        PENDING_BY_DEFINITION => (regs.r15, regs.r12),
        PENDING_BY_RESET => (regs.r14, regs.r12),
        _ => return Err("unknown native pending removal"),
    };
    let array = game.array(state, PENDING, registry::PENDING_STRIDE)?;
    let offset = regs.rbx as usize;
    if owner as usize != state
        || data as usize != array.data
        || regs.rax != u64::from(array.count)
        || !offset.is_multiple_of(registry::PENDING_STRIDE)
    {
        return Err("native pending removal array differs");
    }
    let ordinal = u32::try_from(offset / registry::PENDING_STRIDE)
        .map_err(|_| "native pending removal ordinal overflow")?;
    let row = registry::pending_at(game, array, ordinal)?;
    let matched = match site {
        PENDING_BY_INSTANCE => row.instance == regs.r12 as u32,
        PENDING_BY_DEFINITION => row.definition == regs.rsi as usize,
        _ => row.definition == regs.r13 as usize,
    };
    if !matched {
        return Err("native pending removal identity differs");
    }
    Ok(row.instance)
}

impl World<'_> {
    fn fired_change(&self, state: usize, hour: i32, regs: &Registers, site: Rva) -> Result<Choice> {
        let (owner, event, change) = match site {
            FIRED_INSERT => (regs.r15, regs.r14, Change::FiredMember),
            FIRED_RESOLVE => (regs.r14, regs.r13, Change::FiredMember),
            FIRED_ERASE => (regs.r14, regs.rbx, Change::FiredRemoved),
            FIRED_RESET => (regs.r14, regs.r13, Change::FiredRemoved),
            _ => return Err("unknown native fired registry operation"),
        };
        if owner as usize != state {
            return Err("native fired registry world differs");
        }
        self.fired(hour, event as usize, change)
    }

    fn scheduled(&self, hour: i32, regs: &Registers) -> Result<Choice> {
        let game = self.game;
        let country = regs.r15 as usize;
        let target = self.country_object(country)?;
        let array = game.array(country, DELAYED, 8)?;
        let last = array
            .count
            .checked_sub(1)
            .ok_or("empty native timer append")?;
        let timer = registry::delayed_entry(game, array, last, game.site(DELAYED_EVENT)?)?;
        if array.count != regs.rbx as u32
            || timer.pointer != game.pointer(local(regs, SCHEDULED_TIMER)?, 0)?
        {
            return Err("native timer append identity differs");
        }
        self.delayed(hour, target, timer, &mut game.timer_ids(), None)
    }
}

struct Pass {
    country: usize,
    cursor: u32,
    firing: Option<usize>,
}

impl Pass {
    fn step(
        &mut self,
        world: &World<'_>,
        hour: i32,
        regs: &Registers,
        site: Rva,
    ) -> Result<Vec<Choice>> {
        let game = world.game;
        if self.country != regs.rbx as usize {
            return Err("native timer pass changed owner");
        }
        let owner = world.country_object(self.country)?;
        let array = game.array(self.country, DELAYED, 8)?;
        let ordinal = regs.r15 as u32;
        if site == DELAYED_CHECK {
            let count = array.count.saturating_sub(self.cursor);
            let change = Change::DelayedAdvance {
                count,
                finished: true,
            };
            return Ok(vec![Choice::registry(hour, owner, change, None)]);
        }

        let pointer = regs.r12 as usize;
        let slot = array
            .element(ordinal, 8)
            .ok_or("native timer pass ordinal outside queue")?;
        if pointer == 0 || game.pointer(slot, 0)? != pointer {
            return Err("native timer pass member differs");
        }
        let visited = site == DELAYED_FIRE || self.firing == Some(pointer);
        let end = ordinal + u32::from(visited);
        let count = end
            .checked_sub(self.cursor)
            .ok_or("native timer cursor reversed")?;
        let mut updates = Vec::new();
        if count > 0 {
            let change = Change::DelayedAdvance {
                count,
                finished: false,
            };
            updates.push(Choice::registry(hour, owner, change, None));
        }
        if site == DELAYED_FIRE {
            self.cursor = end;
            self.firing = Some(pointer);
        } else {
            let timer = game
                .timer_ids()
                .live
                .remove(&pointer)
                .filter(|timer| timer.owner == owner.id)
                .ok_or("native timer retired without a matching identity")?;
            let change = Change::DelayedRemoved {
                iteration: true,
                visited,
            };
            updates.push(Choice::registry(hour, owner, change, Some(timer.instance)));
            self.cursor = ordinal;
            self.firing = None;
        }
        Ok(updates)
    }
}

#[derive(Default)]
pub(in crate::native::game) struct Observer {
    pass: Option<Pass>,
}

impl Observer {
    pub(in crate::native::game) fn settled(&self) -> bool {
        self.pass.is_none()
    }

    pub(in crate::native::game) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &Registers,
        site: Rva,
    ) -> Result<Vec<Choice>> {
        if site == DELAYED_BEGIN {
            if self.pass.is_some() {
                return Err("nested native timer pass");
            }
            self.pass = Some(Pass {
                country: regs.rbx as usize,
                cursor: 0,
                firing: None,
            });
            return Ok(Vec::new());
        }
        if site == DELAYED_CHECK
            && (regs.r15 as i32) < game.field::<i32>(regs.rbx as usize, DELAYED + COUNT)?
        {
            return Ok(Vec::new());
        }

        let world = World::read(game, state)?;
        let hour = game.field(state, CURRENT_DATE + 8)?;
        let choice = match site {
            PENDING_STORED => world.pending(hour, posted(game, state, regs)?)?,
            PENDING_BY_INSTANCE | PENDING_BY_DEFINITION | PENDING_BY_RESET => {
                let instance = removed(game, state, regs, site)?;
                Choice::registry(
                    hour,
                    Identity::default(),
                    Change::PendingRemoved,
                    Some(instance),
                )
            }
            FIRED_INSERT | FIRED_RESOLVE | FIRED_ERASE | FIRED_RESET => {
                world.fired_change(state, hour, regs, site)?
            }
            DELAYED_STORED => world.scheduled(hour, regs)?,
            DELAYED_DESTROY => {
                let Some(timer) = game.timer_ids().live.remove(&(regs.rdi as usize)) else {
                    return Ok(Vec::new());
                };
                let owner = world.country(timer.owner)?.0;
                if owner.id != timer.owner {
                    return Err("native cancelled timer owner differs");
                }
                let change = Change::DelayedRemoved {
                    iteration: false,
                    visited: false,
                };
                Choice::registry(hour, owner, change, Some(timer.instance))
            }
            DELAYED_FIRE | DELAYED_RETIRE | DELAYED_CHECK => {
                let pass = self.pass.as_mut().ok_or("unpaired native timer pass")?;
                let updates = pass.step(&world, hour, regs, site);
                if site == DELAYED_CHECK {
                    self.pass = None;
                }
                return updates;
            }
            _ => return Err("unknown native event registry operation"),
        };
        Ok(vec![choice])
    }
}
