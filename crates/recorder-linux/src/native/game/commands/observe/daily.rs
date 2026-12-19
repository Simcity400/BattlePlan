use super::{Context, Event, Game, Update, Watch, combat::Combat};
use crate::native::game::{
    COUNTRY, COUNTRY_PRODUCTION, TICK_BUSY, buildings::construction::BUILDING_LINE,
    politics::power::PowerBatch, production::deliveries::Batch, progress::awards::FuelBatch,
};
use engine_native::ccountry;
use engine_sites::{
    Rva,
    linux::{
        AIR_LOSS_AFTER, AIR_LOSS_BEFORE, BUILDING_RESET, BUILDING_SPEND, CONSTRUCTION_END,
        CONSTRUCTION_LINE, CONSTRUCTION_RESULT, CONSTRUCTION_START, DAILY_COUNTRY_DISPATCH,
        DAILY_CP_ADD, DAILY_CP_RESULT, DAILY_PP_ADD, DAILY_PP_CALCULATE, DAILY_PP_MIO_PRODUCTION,
        DAILY_PP_MIO_RESEARCH, DAILY_PP_MODIFIER, DAILY_PP_RATE, DAILY_PP_RELATION,
        DAILY_PP_RESULT, DAILY_PRODUCTION_COUNTRY, DAILY_PRODUCTION_ROSTER, FUEL_BEGIN,
        FUEL_COUNTRY, FUEL_DISTRIBUTE, FUEL_ENTER, FUEL_EXIT, FUEL_ROSTER, FUEL_SETTLED,
        HOURLY_AIR_END, HOURLY_AIR_START, HOURLY_COMBAT_END, HOURLY_COMBAT_START,
        HOURLY_SESSION_MODE, LINKED_COMPLETION, NAVAL_RESULT_FINISH, NAVAL_RESULT_SELECT,
        PRODUCTION_CREDIT, PRODUCTION_DELIVERY, PRODUCTION_ENTER, PRODUCTION_EXIT,
        PRODUCTION_ROCKET, RAIL_PROGRESS,
    },
};
use replay_recording::command_packet::Control;
use std::io;

// Linux exposes four x86-64 hardware slots per thread. Ownership changes can
// reset construction orders at any time, including between hours. Watch that
// setter except during speed commands and the serial country production pass.
// The session defers dispatch while EXECUTING is set. Its slot follows the
// daily pass, with the flag and execution counter checked before restoring it.
pub(super) struct Schedule {
    pub(super) normal: [Watch; 4],
    reset: Option<Watch>,
    tick: Option<Tick>,
    speed: Option<u64>,
    dispatched: bool,
    produced: bool,
    countries: std::ops::Range<u64>,
    country: Option<usize>,
    batch: Batch,
    combat: Combat,
    fuel: FuelBatch,
    power: PowerBatch,
}

struct Tick {
    stack: u64,
    hour: i32,
    count: u32,
}

const COUNTRY_COUNT_LOCAL: usize = 0x548;
const SKIP_HOURLY_SESSION_MODE: u32 = 11;

const CONSTRUCTION: [Rva; 4] = [
    CONSTRUCTION_LINE,
    CONSTRUCTION_RESULT,
    RAIL_PROGRESS,
    CONSTRUCTION_END,
];
const BUILDING: [Rva; 4] = [
    BUILDING_SPEND,
    CONSTRUCTION_RESULT,
    LINKED_COMPLETION,
    BUILDING_RESET,
];

impl Schedule {
    pub(super) fn new(normal: [Watch; 4]) -> Self {
        Self {
            normal,
            reset: None,
            tick: None,
            speed: None,
            dispatched: false,
            produced: false,
            countries: 0..0,
            country: None,
            batch: Batch::default(),
            combat: Combat::default(),
            fuel: FuelBatch::default(),
            power: PowerBatch::default(),
        }
    }

    pub(super) fn probe(&mut self, game: &Game, slot: &mut Event) -> io::Result<bool> {
        let reset = Watch::execute(game.site(BUILDING_RESET).map_err(io::Error::other)?);
        if let Err(error) = slot.retarget(reset) {
            eprintln!("Native daily production observation unavailable: {error}");
            return Ok(false);
        }
        self.reset = Some(reset);
        Ok(true)
    }

    fn sites(game: &Game, events: &mut [Event; 4], sites: [Rva; 4]) -> io::Result<()> {
        for (event, site) in events.iter_mut().zip(sites) {
            event.execute(game, site)?;
        }
        Ok(())
    }

    pub(super) fn command(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        rsp: u64,
        update: &Update,
    ) -> io::Result<bool> {
        let Some(reset) = self.reset else {
            return Ok(false);
        };
        match update {
            Update::Command(command) if matches!(command.clock, Some((Control::Speed, _))) => {
                if self.speed.replace(rsp).is_some() {
                    return Err(io::Error::other("nested native speed command"));
                }
                events[3].retarget(self.normal[3])?;
            }
            Update::Executed(_, _) if self.speed == Some(rsp) => {
                events[3].retarget(reset)?;
                self.speed = None;
            }
            Update::Command(command) if command.hourly => {
                if self.tick.is_some() {
                    return Err(io::Error::other("nested native hourly update"));
                }
                self.tick = Some(Tick {
                    stack: rsp,
                    hour: command.mode.hour,
                    count: context
                        .expected_count
                        .ok_or_else(|| io::Error::other("unknown native command counter"))?,
                });
                self.dispatched = false;
                self.produced = false;
                events[0].execute(&context.game, HOURLY_SESSION_MODE)?;
            }
            Update::Executed(mode, _)
                if self.tick.as_ref().is_some_and(|tick| tick.stack == rsp) =>
            {
                let tick = self.tick.take().unwrap();
                if mode.hour == tick.hour && !self.dispatched {
                    return Ok(false);
                }
                if tick.hour.checked_add(1) != Some(mode.hour)
                    || context
                        .game
                        .field::<u8>(context.state, TICK_BUSY)
                        .map_err(io::Error::other)?
                        != 0
                {
                    return Err(io::Error::other(
                        "native hourly update ended at an unexpected hour",
                    ));
                }
                if mode.hour.rem_euclid(24) == 0 && !self.produced {
                    self.missed(context, self.dispatched);
                }
                self.combat.publish(context);
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }

    pub(super) fn missed(&self, context: &mut Context, dispatched: bool) {
        if self.reset.is_some() {
            let mut batch = Batch::default();
            batch.fail("native daily production update was not observed");
            context.publish(Ok(Update::Production(Box::new(batch))));
            let mut power = Box::<PowerBatch>::default();
            power.fail("native daily power update was not observed");
            context.publish(Ok(Update::Power(power)));
        }
        if !dispatched {
            context.publish(Ok(Update::PrunedEquipment(Err(
                "native combat log prune was not observed",
            ))));
        }
    }

    fn resume(
        &self,
        context: &Context,
        events: &mut [Event; 4],
        next: Option<Rva>,
    ) -> io::Result<()> {
        let game = &context.game;
        let count = game
            .field::<u32>(context.session, super::super::EXECUTED_COUNT)
            .map_err(io::Error::other)?;
        if !context.executing().map_err(io::Error::other)?
            || self.tick.as_ref().is_none_or(|tick| tick.count != count)
        {
            return Err(io::Error::other(
                "native command executed inside the guarded hourly update",
            ));
        }
        let mut watches = self.normal;
        if let Some(site) = next {
            watches[0] = Watch::execute(game.site(site).map_err(io::Error::other)?);
        }
        watches[3] = self
            .reset
            .ok_or_else(|| io::Error::other("native reset watch missing"))?;
        for (event, watch) in events.iter_mut().zip(watches) {
            event.retarget(watch)?;
        }
        Ok(())
    }

    fn next_producer(&self) -> Option<Rva> {
        (!self.countries.is_empty()).then_some(DAILY_PRODUCTION_COUNTRY)
    }

    fn active_country(game: &Game, country: usize) -> io::Result<bool> {
        game.check(country, COUNTRY, "native hourly country mismatch")
            .map_err(io::Error::other)?;
        let owned = game
            .field::<i32>(country, ccountry::OWNED_STATE_COUNT)
            .map_err(io::Error::other)?;
        if owned < 0 {
            return Err(io::Error::other("invalid native country ownership count"));
        }
        Ok(owned > 0)
    }

    fn next_fuel(&self) -> Rva {
        if self.countries.is_empty() {
            FUEL_EXIT
        } else {
            FUEL_COUNTRY
        }
    }

    fn fuel(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        if !matches!(site, FUEL_ROSTER | FUEL_COUNTRY) {
            self.fuel.hit(game, regs, site);
        }
        match site {
            FUEL_ROSTER => {
                if regs.r13 != context.state as u64 || regs.r14 > i32::MAX as u64 {
                    return Err(io::Error::other("invalid native fuel roster"));
                }
                self.countries = 1..regs.r14;
                events[0].execute(game, self.next_fuel())?;
            }
            FUEL_COUNTRY => {
                if self.countries.next() != Some(regs.r15) || self.countries.end != regs.r14 {
                    return Err(io::Error::other("native fuel country skipped"));
                }
                let next = if Self::active_country(game, regs.rdi as usize)? {
                    FUEL_ENTER
                } else {
                    self.next_fuel()
                };
                events[0].execute(game, next)?;
            }
            FUEL_ENTER => events[0].execute(game, FUEL_BEGIN)?,
            FUEL_BEGIN => {
                // The status routine has zero to three priority groups.
                // Restore the pause watch before dispatch between countries.
                events[0].execute(game, FUEL_SETTLED)?;
                events[2].execute(game, FUEL_DISTRIBUTE)?;
            }
            FUEL_DISTRIBUTE => {}
            FUEL_SETTLED => {
                events[2].retarget(self.normal[2])?;
                events[0].execute(game, self.next_fuel())?;
            }
            FUEL_EXIT => {
                self.resume(context, events, Some(HOURLY_COMBAT_START))?;
                context.publish(Ok(Update::Fuel(Box::new(std::mem::take(&mut self.fuel)))));
            }
            _ => return Err(io::Error::other("unexpected native fuel update site")),
        }
        Ok(())
    }

    fn power(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        if site != DAILY_PP_CALCULATE {
            self.power.hit(game, regs, site);
        }
        match site {
            DAILY_PP_CALCULATE => events[0].execute(game, DAILY_PP_MODIFIER)?,
            DAILY_PP_MODIFIER => Self::sites(
                game,
                events,
                [
                    DAILY_PP_RATE,
                    DAILY_PP_RELATION,
                    DAILY_PP_MIO_RESEARCH,
                    DAILY_PP_MIO_PRODUCTION,
                ],
            )?,
            DAILY_PP_RELATION | DAILY_PP_MIO_RESEARCH | DAILY_PP_MIO_PRODUCTION => {}
            DAILY_PP_RATE => self.resume(context, events, Some(DAILY_PP_ADD))?,
            DAILY_PP_ADD => events[0].execute(game, DAILY_PP_RESULT)?,
            DAILY_PP_RESULT => events[0].execute(game, DAILY_CP_ADD)?,
            DAILY_CP_ADD => events[0].execute(game, DAILY_CP_RESULT)?,
            DAILY_CP_RESULT => {
                if self.country.take() != Some(regs.r15 as usize) {
                    return Err(io::Error::other("native power update changed country"));
                }
                self.resume(context, events, self.next_producer())?;
                context.publish(Ok(Update::Power(Box::new(std::mem::take(&mut self.power)))));
            }
            _ => return Err(io::Error::other("unexpected native power update site")),
        }
        Ok(())
    }

    pub(super) fn hit(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        marker: usize,
    ) -> io::Result<()> {
        let game = &context.game;
        if regs.rip != marker as u64 {
            return Err(io::Error::other("unexpected native daily update site"));
        }
        let site = game
            .image
            .which(marker)
            .ok_or_else(|| io::Error::other("unknown native daily site"))?;
        if site == BUILDING_RESET {
            context.mode().map_err(io::Error::other)?;
            let mut batch = Box::<Batch>::default();
            batch.construction(game, regs, site);
            context.publish(Ok(Update::Production(batch)));
            return Ok(());
        }
        if self.tick.is_none() {
            return Err(io::Error::other(
                "native production outside an hourly update",
            ));
        }
        match site {
            HOURLY_SESSION_MODE => {
                // CHourlyTickCommand can skip its update in this session mode.
                // Restore the return watch immediately if it takes that branch.
                if regs.rax as u32 == SKIP_HOURLY_SESSION_MODE {
                    events[0].retarget(self.normal[0])?;
                } else {
                    self.combat.begin(context);
                    events[0].execute(game, HOURLY_AIR_START)?;
                }
            }
            HOURLY_AIR_START => self.combat.enter(context, events, regs, HOURLY_AIR_END)?,
            HOURLY_COMBAT_START => self
                .combat
                .enter(context, events, regs, HOURLY_COMBAT_END)?,
            AIR_LOSS_BEFORE | AIR_LOSS_AFTER | NAVAL_RESULT_SELECT | NAVAL_RESULT_FINISH => {
                self.combat.hit(context, events, regs, site)?;
            }
            HOURLY_AIR_END | HOURLY_COMBAT_END => {
                self.combat.hit(context, events, regs, site)?;
                let mode = context.mode().map_err(io::Error::other)?;
                let next = if site == HOURLY_AIR_END {
                    Some(FUEL_ROSTER)
                } else {
                    (mode.hour.rem_euclid(24) == 0).then_some(DAILY_COUNTRY_DISPATCH)
                };
                self.resume(context, events, next)?;
                context.publish(Ok(Update::Check(mode)));
            }
            FUEL_ROSTER | FUEL_COUNTRY | FUEL_ENTER | FUEL_BEGIN | FUEL_DISTRIBUTE
            | FUEL_SETTLED | FUEL_EXIT => {
                self.fuel(context, events, regs, site)?;
            }
            DAILY_COUNTRY_DISPATCH => {
                let mode = context.mode().map_err(io::Error::other)?;
                if regs.rax != context.state as u64 || mode.hour.rem_euclid(24) != 0 {
                    return Err(io::Error::other("unexpected native daily campaign"));
                }
                self.dispatched = true;
                let rows = game.pruned_equipment(context.state);
                events[0].execute(game, DAILY_PRODUCTION_ROSTER)?;
                context.publish(Ok(Update::PrunedEquipment(rows)));
            }
            DAILY_PRODUCTION_ROSTER => {
                let local = (regs.rbp as usize)
                    .checked_sub(COUNTRY_COUNT_LOCAL)
                    .ok_or_else(|| io::Error::other("invalid native production roster local"))?;
                let count = game.field::<u64>(local, 0).map_err(io::Error::other)?;
                if count > i32::MAX as u64 {
                    return Err(io::Error::other("invalid native production roster size"));
                }
                // The game skips the reserved country at index zero.
                self.countries = 1..count;
                self.resume(context, events, self.next_producer())?;
            }
            DAILY_PRODUCTION_COUNTRY => {
                if self.countries.next() != Some(regs.rbx) {
                    return Err(io::Error::other("native production country skipped"));
                }
                let country = regs.rdi as usize;
                // The serial country method skips production for landless
                // countries. Only an active country's call enters the pass.
                if Self::active_country(game, country)? {
                    self.country = Some(country);
                    events[0].execute(game, PRODUCTION_ENTER)?;
                } else if self.countries.is_empty() {
                    self.resume(context, events, None)?;
                }
            }
            PRODUCTION_ENTER => {
                let production = game
                    .pointer(regs.r15 as usize, COUNTRY_PRODUCTION)
                    .map_err(io::Error::other)?;
                if self.country != Some(regs.r15 as usize)
                    || production == 0
                    || regs.rdi != production as u64
                {
                    return Err(io::Error::other(
                        "unexpected native country production status",
                    ));
                }
                Self::sites(
                    game,
                    events,
                    [
                        PRODUCTION_CREDIT,
                        PRODUCTION_DELIVERY,
                        CONSTRUCTION_START,
                        PRODUCTION_EXIT,
                    ],
                )?;
            }
            PRODUCTION_DELIVERY => self.batch.delivery(game, regs),
            PRODUCTION_CREDIT => self.batch.credit(game, regs),
            PRODUCTION_ROCKET => self.batch.rocket(game, regs),
            CONSTRUCTION_START => Self::sites(game, events, CONSTRUCTION)?,
            CONSTRUCTION_LINE => {
                self.batch.construction(game, regs, site);
                if game.image.which(regs.rax as usize) == Some(BUILDING_LINE) {
                    Self::sites(game, events, BUILDING)?;
                }
            }
            CONSTRUCTION_RESULT => {
                self.batch.construction(game, regs, site);
                Self::sites(game, events, CONSTRUCTION)?;
            }
            BUILDING_SPEND | LINKED_COMPLETION | RAIL_PROGRESS => {
                self.batch.construction(game, regs, site);
            }
            CONSTRUCTION_END => {
                Self::sites(
                    game,
                    events,
                    [
                        PRODUCTION_CREDIT,
                        PRODUCTION_DELIVERY,
                        PRODUCTION_ROCKET,
                        PRODUCTION_EXIT,
                    ],
                )?;
            }
            PRODUCTION_EXIT => {
                if self.country != Some(regs.r15 as usize) {
                    return Err(io::Error::other("native production exit changed country"));
                }
                self.produced = true;
                self.resume(context, events, Some(DAILY_PP_CALCULATE))?;
                self.power.start(
                    regs.r15 as usize,
                    context.mode().map_err(io::Error::other)?.hour,
                );
                if !self.batch.is_empty() {
                    context.publish(Ok(Update::Production(Box::new(std::mem::take(
                        &mut self.batch,
                    )))));
                }
                if let Some(mode) = context.verify() {
                    context.publish(Ok(Update::Check(mode)));
                }
            }
            DAILY_PP_CALCULATE
            | DAILY_PP_MODIFIER
            | DAILY_PP_RELATION
            | DAILY_PP_MIO_RESEARCH
            | DAILY_PP_MIO_PRODUCTION
            | DAILY_PP_RATE
            | DAILY_PP_ADD
            | DAILY_PP_RESULT
            | DAILY_CP_ADD
            | DAILY_CP_RESULT => self.power(context, events, regs, site)?,
            _ => return Err(io::Error::other("unexpected native production phase")),
        }
        Ok(())
    }
}
