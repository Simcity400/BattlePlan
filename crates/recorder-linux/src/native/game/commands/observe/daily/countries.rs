use super::{Context, Event, Game, Schedule, Update};
use crate::native::game::{intel::completions, market::events::LeaseFuel};
use engine_native::coperation_instance;
use engine_sites::{
    Rva,
    linux::{
        ARMY_OVERRUN, ATTRITION_POSITIVE, ATTRITION_REMOVE, ATTRITION_REMOVED, ATTRITION_RETURN,
        COMBAT_SIDE_REFRESH, FUEL_BEGIN, FUEL_COUNTRY, FUEL_DISTRIBUTE, FUEL_ENTER, FUEL_EXIT,
        FUEL_ROSTER, FUEL_SETTLED, HOURLY_COMBAT_START, LAND_COMBAT_OPENED, LEASE_FUEL,
        LEASE_FUEL_END, NUCLEAR_BEGIN, NUCLEAR_BUILDING, NUCLEAR_BUILDING_END, NUCLEAR_END,
        NUCLEAR_IMPACT, NUCLEAR_NOTIFY, NUCLEAR_SUPPORT, NUCLEAR_SUPPORT_END, NUCLEAR_UNITS,
        NUCLEAR_UNITS_END, NUCLEAR_WING, NUCLEAR_WING_END, NUCLEAR_WINGS_END, OPERATION_COMPLETION,
        OPERATION_COUNT, OPERATION_ENTRY, OPERATION_TARGET, SCRIPT_ACCEPTED, SCRIPT_BEFORE,
        SCRIPT_COUNTRY, SCRIPT_END, SCRIPT_OPEN, SCRIPT_PLAYER, SCRIPT_REQUEST_RETURN,
        SCRIPT_RETURN, SCRIPT_ROSTER, SCRIPT_VIEWER, WINDOW_BUILD,
    },
};
use std::io;

const OPERATION_LOCAL: usize = 0x30;

impl Schedule {
    fn next_script(&self) -> Rva {
        if self.countries.is_empty() {
            SCRIPT_END
        } else {
            SCRIPT_COUNTRY
        }
    }

    fn next_operation(&self) -> Rva {
        if self.instances.is_empty() {
            SCRIPT_RETURN
        } else {
            OPERATION_ENTRY
        }
    }

    fn operation(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<Rva> {
        match site {
            OPERATION_COUNT => {
                if regs.rcx > i32::MAX as u64 {
                    return Err(io::Error::other("invalid native operation count"));
                }
                self.instances = 0..regs.rcx;
            }
            OPERATION_ENTRY => {
                if self.instances.next().map(|i| i * 8) != Some(regs.r15) {
                    return Err(io::Error::other("native operation skipped"));
                }
                if regs.rax != 0 {
                    return Ok(OPERATION_TARGET);
                }
            }
            OPERATION_TARGET => {
                let instance = (regs.rbp as usize)
                    .checked_sub(OPERATION_LOCAL)
                    .ok_or_else(|| io::Error::other("invalid native operation local"))?;
                let operation = game.pointer(instance, 0).map_err(io::Error::other)?;
                if Self::active_country(game, regs.rax as usize)?
                    && game
                        .field::<i32>(operation, coperation_instance::DURATION_DAYS)
                        .map_err(io::Error::other)?
                        != 0
                    && game
                        .field::<u8>(operation, coperation_instance::TERMINAL)
                        .map_err(io::Error::other)?
                        == 0
                {
                    return Ok(OPERATION_COMPLETION);
                }
            }
            OPERATION_COMPLETION => self.operations.hit(game, regs),
            _ => return Err(io::Error::other("unexpected native operation site")),
        }
        Ok(self.next_operation())
    }

    fn scripts(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        let next = match site {
            SCRIPT_ROSTER => {
                if regs.r13 != context.state as u64 || regs.r14 > i32::MAX as u64 {
                    return Err(io::Error::other("invalid native script roster"));
                }
                self.operations =
                    completions::Batch::new(context.mode().map_err(io::Error::other)?.hour);
                self.countries = 1..regs.r14;
                self.next_script()
            }
            SCRIPT_COUNTRY => {
                if self.countries.next() != Some(regs.rbx) || self.countries.end != regs.r14 {
                    return Err(io::Error::other("native script country skipped"));
                }
                if Self::active_country(game, regs.rdi as usize)? {
                    OPERATION_COUNT
                } else {
                    self.next_script()
                }
            }
            OPERATION_COUNT | OPERATION_ENTRY | OPERATION_TARGET | OPERATION_COMPLETION => {
                match self.operation(game, regs, site) {
                    Ok(next) => next,
                    Err(_) => {
                        self.operations
                            .fail("native operation loop could not be followed");
                        SCRIPT_RETURN
                    }
                }
            }
            SCRIPT_RETURN => {
                if game.image.which(events[2].watch.address) != Some(SCRIPT_BEFORE) {
                    return Err(io::Error::other("native event dispatch did not finish"));
                }
                self.next_script()
            }
            SCRIPT_BEFORE
            | SCRIPT_ACCEPTED
            | SCRIPT_VIEWER
            | SCRIPT_PLAYER
            | SCRIPT_OPEN
            | SCRIPT_REQUEST_RETURN => {
                let previous = game
                    .image
                    .which(events[0].watch.address)
                    .ok_or_else(|| io::Error::other("unknown native event continuation"))?;
                let (next, choices) =
                    self.dispatch
                        .hit(game, context.state, regs, site, previous)?;
                if next == SCRIPT_REQUEST_RETURN {
                    let slot = events
                        .iter()
                        .position(|slot| {
                            game.image.which(slot.watch.address) == Some(SCRIPT_BEFORE)
                        })
                        .ok_or_else(|| io::Error::other("native event dispatch watch missing"))?;
                    events[slot].execute(game, WINDOW_BUILD)?;
                    self.window_slot = Some(slot);
                } else if site == SCRIPT_REQUEST_RETURN {
                    let slot = self
                        .window_slot
                        .take()
                        .ok_or_else(|| io::Error::other("unpaired native event window request"))?;
                    events[slot].execute(game, SCRIPT_BEFORE)?;
                }
                events[0].execute(game, next)?;
                for choice in choices {
                    context.publish(Ok(Update::Choice(choice)));
                }
                return Ok(());
            }
            SCRIPT_END => {
                if regs.r13 != context.state as u64
                    || !self.countries.is_empty()
                    || game.image.which(events[2].watch.address) != Some(SCRIPT_BEFORE)
                {
                    return Err(io::Error::other("native script roster incomplete"));
                }
                let hour = context.mode().map_err(io::Error::other)?.hour;
                self.resume(context, events, Some(FUEL_ROSTER))?;
                context.publish(Ok(Update::ScriptPass {
                    hour,
                    operations: Box::new(std::mem::take(&mut self.operations)),
                }));
                return Ok(());
            }
            _ => return Err(io::Error::other("unexpected native script site")),
        };
        events[0].execute(game, next)
    }

    fn next_fuel(&self) -> Rva {
        if self.countries.is_empty() {
            FUEL_EXIT
        } else {
            FUEL_COUNTRY
        }
    }

    fn movement(&self, game: &Game, events: &mut [Event; 4]) -> io::Result<()> {
        let next = if self.attrition_targets.as_slice().is_empty() {
            FUEL_ENTER
        } else {
            ATTRITION_POSITIVE
        };
        events[0].execute(game, next)?;
        events[2].execute(game, COMBAT_SIDE_REFRESH)
    }

    fn attrition_only(&mut self, game: &Game, events: &mut [Event; 4]) -> io::Result<()> {
        self.combat
            .engagements
            .fail("native movement refresh observation incomplete");
        self.combat
            .land
            .edge_failure("native movement roster unavailable or changed");
        self.attrition_targets = Default::default();
        events[0].execute(game, FUEL_ENTER)?;
        events[2].execute(game, ATTRITION_REMOVE)
    }

    fn fuel(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        if matches!(
            site,
            FUEL_ENTER | FUEL_BEGIN | FUEL_DISTRIBUTE | FUEL_SETTLED | FUEL_EXIT
        ) {
            self.fuel.hit(game, regs, site);
        }
        match site {
            FUEL_ROSTER => {
                if regs.r13 != context.state as u64 || regs.r14 > i32::MAX as u64 {
                    return Err(io::Error::other("invalid native fuel roster"));
                }
                self.combat.land.begin_edges();
                self.countries = 1..regs.r14;
                events[0].execute(game, self.next_fuel())?;
            }
            FUEL_COUNTRY => {
                if self.countries.next() != Some(regs.r15) || self.countries.end != regs.r14 {
                    return Err(io::Error::other("native fuel country skipped"));
                }
                let country = regs.rdi as usize;
                if !Self::active_country(game, country)? {
                    return events[0].execute(game, self.next_fuel());
                }
                events[1].execute(game, ARMY_OVERRUN)?;
                let Ok(targets) = game.attrition_roster(country) else {
                    return self.attrition_only(game, events);
                };
                self.attrition_targets = targets.into_iter();
                self.movement(game, events)?;
            }
            COMBAT_SIDE_REFRESH => {
                if self.combat.engagements.refresh(game, context.state, regs) {
                    events[1].execute(game, LAND_COMBAT_OPENED)?;
                }
            }
            LAND_COMBAT_OPENED => {
                self.combat.land.opening(game, regs);
                events[1].execute(game, ARMY_OVERRUN)?;
            }
            ARMY_OVERRUN => {
                self.combat.land.overrun(game, regs, context.state);
                self.combat.losses.overrun(game, regs, context.state);
            }
            ATTRITION_POSITIVE => {
                if self.attrition_targets.as_slice().first() != Some(&(regs.rdi as usize)) {
                    return self.attrition_only(game, events);
                }
                events[0].execute(game, ATTRITION_RETURN)?;
                events[2].execute(game, ATTRITION_REMOVE)?;
            }
            ATTRITION_RETURN => {
                if self.attrition_targets.next() != Some(regs.r12 as usize)
                    || game.image.which(events[2].watch.address) != Some(ATTRITION_REMOVE)
                {
                    self.attrition
                        .fail("native attrition changed division or did not finish");
                    return self.attrition_only(game, events);
                }
                self.movement(game, events)?;
            }
            ATTRITION_REMOVE => {
                self.attrition.before(game, regs, context.state);
                events[2].execute(game, ATTRITION_REMOVED)?;
            }
            ATTRITION_REMOVED => {
                self.attrition.after(game, regs);
                events[2].execute(game, ATTRITION_REMOVE)?;
            }
            FUEL_ENTER => {
                if game.image.which(events[1].watch.address) != Some(ARMY_OVERRUN) {
                    self.combat
                        .land
                        .edge_failure("native combat opening did not finish");
                    self.combat
                        .engagements
                        .fail("native movement refresh observation incomplete");
                }
                if !matches!(
                    game.image.which(events[2].watch.address),
                    Some(ATTRITION_REMOVE | COMBAT_SIDE_REFRESH)
                ) {
                    self.attrition
                        .fail("native attrition removal did not finish");
                }
                events[1].retarget(self.normal[1])?;
                events[2].retarget(self.normal[2])?;
                events[0].execute(game, FUEL_BEGIN)?;
            }
            FUEL_BEGIN => {
                events[0].execute(game, LEASE_FUEL_END)?;
                events[2].execute(game, LEASE_FUEL)?;
            }
            LEASE_FUEL => {
                let fuel = LeaseFuel::read(game, regs);
                context.publish(Ok(Update::LeaseFuel(fuel)));
            }
            LEASE_FUEL_END => {
                events[0].execute(game, FUEL_SETTLED)?;
                events[2].execute(game, FUEL_DISTRIBUTE)?;
            }
            FUEL_DISTRIBUTE => {}
            FUEL_SETTLED => {
                events[2].retarget(self.normal[2])?;
                events[0].execute(game, self.next_fuel())?;
            }
            FUEL_EXIT => {
                self.resume(context, events, Some(NUCLEAR_BEGIN))?;
                context.publish(Ok(Update::Fuel(Box::new(std::mem::take(&mut self.fuel)))));
                context.publish(Ok(Update::Attrition(Box::new(std::mem::take(
                    &mut self.attrition,
                )))));
            }
            _ => return Err(io::Error::other("unexpected native fuel update site")),
        }
        Ok(())
    }

    fn strikes(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        match site {
            NUCLEAR_BEGIN => {
                if regs.r13 != context.state as u64 || self.strike_stack.replace(regs.rsp).is_some()
                {
                    return Err(io::Error::other("unexpected native nuclear pass"));
                }
                events[0].execute(game, NUCLEAR_END)?;
                events[2].execute(game, NUCLEAR_IMPACT)?;
                events[1].execute(game, SCRIPT_BEFORE)?;
            }
            NUCLEAR_END => {
                if regs.r13 != context.state as u64 || self.strike_stack.take() != Some(regs.rsp) {
                    return Err(io::Error::other("unexpected native nuclear return"));
                }
                self.resume(context, events, Some(HOURLY_COMBAT_START))?;
                context.publish(Ok(Update::Strikes(Box::new(std::mem::take(
                    &mut self.strikes,
                )))));
            }
            NUCLEAR_NOTIFY => {
                self.strikes.notify(game, regs);
                events[0].execute(game, NUCLEAR_END)?;
                events[1].execute(game, SCRIPT_BEFORE)?;
                events[2].execute(game, NUCLEAR_IMPACT)?;
            }
            NUCLEAR_IMPACT | NUCLEAR_SUPPORT | NUCLEAR_SUPPORT_END | NUCLEAR_UNITS
            | NUCLEAR_UNITS_END | NUCLEAR_WINGS_END | NUCLEAR_WING | NUCLEAR_WING_END
            | NUCLEAR_BUILDING | NUCLEAR_BUILDING_END => {
                let [first, second] = self.strikes.hit(game, regs, context.state, site);
                events[0].execute(game, NUCLEAR_NOTIFY)?;
                events[1].execute(game, first)?;
                events[2].execute(game, second)?;
            }
            _ => return Err(io::Error::other("unexpected native nuclear strike site")),
        }
        Ok(())
    }

    pub(super) fn hourly_country(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        match site {
            SCRIPT_ROSTER
            | SCRIPT_COUNTRY
            | SCRIPT_RETURN
            | SCRIPT_END
            | SCRIPT_BEFORE
            | SCRIPT_ACCEPTED
            | SCRIPT_VIEWER
            | SCRIPT_PLAYER
            | SCRIPT_OPEN
            | SCRIPT_REQUEST_RETURN
            | OPERATION_COUNT
            | OPERATION_ENTRY
            | OPERATION_TARGET
            | OPERATION_COMPLETION => self.scripts(context, events, regs, site),
            FUEL_ROSTER | FUEL_COUNTRY | FUEL_ENTER | FUEL_BEGIN | FUEL_DISTRIBUTE
            | COMBAT_SIDE_REFRESH | LAND_COMBAT_OPENED | ARMY_OVERRUN | ATTRITION_POSITIVE
            | ATTRITION_RETURN | FUEL_SETTLED | FUEL_EXIT | ATTRITION_REMOVE
            | ATTRITION_REMOVED | LEASE_FUEL | LEASE_FUEL_END => {
                self.fuel(context, events, regs, site)
            }
            _ => self.strikes(context, events, regs, site),
        }
    }
}
