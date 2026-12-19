mod countries;

use super::{Context, Event, Game, Update, Watch, combat::Combat};
use crate::native::game::{
    COUNTRY, COUNTRY_PRODUCTION, TICK_BUSY,
    buildings::construction::BUILDING_LINE,
    destruction,
    experience::Reset,
    feed::Dispatch,
    intel::completions,
    market::events::Batch as Market,
    politics::power::{Government, PowerBatch},
    production::deliveries::Batch,
    progress::awards::FuelBatch,
    strikes,
};
use engine_native::ccountry;
use engine_sites::{
    Rva,
    linux::{
        BUILDING_DAMAGE_AFTER, BUILDING_DAMAGE_BEFORE, BUILDING_LEVEL_NOTIFICATION, BUILDING_RESET,
        BUILDING_SPEND, COMBAT_REFRESH_ALL, CONSTRUCTION_END, CONSTRUCTION_LINE,
        CONSTRUCTION_RESULT, CONSTRUCTION_START, DAILY_COUNTRY_DISPATCH, DAILY_CP_ADD,
        DAILY_CP_RESULT, DAILY_MARKET_ENTER, DAILY_MARKET_EXIT, DAILY_PP_ADD, DAILY_PP_CALCULATE,
        DAILY_PP_MIO_PRODUCTION, DAILY_PP_MIO_RESEARCH, DAILY_PP_MODIFIER, DAILY_PP_RATE,
        DAILY_PP_RELATION, DAILY_PP_RESULT, DAILY_PRODUCTION_COUNTRY, DAILY_PRODUCTION_ROSTER,
        DAILY_RESISTANCE_ENTER, DAILY_RESISTANCE_EXIT, DAILY_XP_RESET, DEFERRED_DELETE,
        DEFERRED_DELETED, GARRISON_DAMAGE_AFTER, GARRISON_DAMAGE_BEFORE, GOVERNMENT_CHANGED,
        HOURLY_AIR_END, HOURLY_AIR_START, HOURLY_COMBAT_END, HOURLY_COMBAT_START,
        HOURLY_RETIRE_ENTER, HOURLY_RETIRE_EXIT, HOURLY_SESSION_MODE, LINKED_COMPLETION,
        MARKET_DELIVERY, MARKET_PAYMENT, PRODUCTION_CREDIT, PRODUCTION_DELIVERY, PRODUCTION_ENTER,
        PRODUCTION_EXIT, PRODUCTION_ROCKET, RAIL_PROGRESS, RESISTANCE_ACTIVITY,
        RESISTANCE_ACTIVITY_RETURN, SCORCH_RETURN, SCRIPT_BEFORE, SCRIPT_ROSTER, WEEKLY_BRANCH,
        WEEKLY_STATES_ENTER, WEEKLY_STATES_EXIT,
    },
};
use replay_recording::command_packet::Control;
use std::io;

pub(super) struct Schedule {
    pub(super) normal: [Watch; 4],
    reset: Option<Watch>,
    tick: Option<Tick>,
    speed: Option<u64>,
    effects: Vec<(u64, Watch)>,
    dispatched: bool,
    produced: bool,
    countries: std::ops::Range<u64>,
    country: Option<usize>,
    batch: Batch,
    combat: Combat,
    fuel: FuelBatch,
    attrition: destruction::Batch,
    attrition_targets: std::vec::IntoIter<usize>,
    operations: completions::Batch,
    dispatch: Dispatch,
    window_slot: Option<usize>,
    instances: std::ops::Range<u64>,
    strikes: strikes::Batch,
    strike_stack: Option<u64>,
    market: Market,
    market_stack: Option<u64>,
    retirement_stack: Option<u64>,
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
    pub(super) fn can_retarget(&self) -> bool {
        self.reset.is_some()
    }

    pub(super) fn new(normal: [Watch; 4]) -> Self {
        Self {
            normal,
            reset: None,
            tick: None,
            speed: None,
            effects: Vec::new(),
            dispatched: false,
            produced: false,
            countries: 0..0,
            country: None,
            batch: Batch::default(),
            combat: Combat::default(),
            fuel: FuelBatch::default(),
            attrition: destruction::Batch::default(),
            attrition_targets: Default::default(),
            operations: completions::Batch::default(),
            dispatch: Dispatch::default(),
            window_slot: None,
            instances: 0..0,
            strikes: strikes::Batch::default(),
            strike_stack: None,
            market: Market::default(),
            market_stack: None,
            retirement_stack: None,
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
        if let Update::Command(command) = update
            && !command.hourly
        {
            self.effects.push((rsp, events[2].watch));
            if let Some(target) = command.controller_change {
                self.combat.engagements.controller(target);
                events[2].execute(&context.game, COMBAT_REFRESH_ALL)?;
            } else if command.scorch {
                events[2].execute(&context.game, SCORCH_RETURN)?;
            } else if command.clock.is_some() {
                events[2].retarget(self.normal[2])?;
            } else {
                events[2].execute(&context.game, GOVERNMENT_CHANGED)?;
            }
        } else if matches!(update, Update::Executed(_, _))
            && self.effects.last().is_some_and(|&(stack, _)| stack == rsp)
        {
            let (_, watch) = self.effects.pop().unwrap();
            events[2].retarget(watch)?;
        }
        match update {
            Update::Command(command)
                if command
                    .clock
                    .is_some_and(|clock| clock.control == Control::Speed) =>
            {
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
            let execute = |site| {
                game.site(site)
                    .map(Watch::execute)
                    .map_err(io::Error::other)
            };
            watches[0] = execute(site)?;
            if matches!(site, DAILY_PP_CALCULATE | DAILY_PP_ADD) {
                watches[1] = execute(SCRIPT_BEFORE)?;
                watches[2] = execute(GOVERNMENT_CHANGED)?;
            } else {
                watches[2] = execute(SCRIPT_BEFORE)?;
            }
        }
        watches[3] = self
            .reset
            .ok_or_else(|| io::Error::other("native reset watch missing"))?;
        for (event, watch) in events.iter_mut().zip(watches) {
            event.retarget(watch)?;
        }
        Ok(())
    }

    fn next_producer(&self) -> Rva {
        if self.countries.is_empty() {
            DAILY_MARKET_ENTER
        } else {
            DAILY_PRODUCTION_COUNTRY
        }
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
            DAILY_CP_ADD => {
                events[0].execute(game, DAILY_CP_RESULT)?;
                events[1].retarget(self.normal[1])?;
            }
            DAILY_CP_RESULT => {
                if self.country != Some(regs.r15 as usize) {
                    return Err(io::Error::other("native power update changed country"));
                }
                events[0].execute(game, DAILY_XP_RESET)?;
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
        if let Some(slot) = self.window_slot
            && events[slot].watch.address == marker
        {
            let next = self.dispatch.presentation(game, regs, site)?;
            return events[slot].execute(game, next);
        }
        if site == BUILDING_RESET {
            context.mode().map_err(io::Error::other)?;
            let mut batch = Box::<Batch>::default();
            batch.construction(game, regs, site);
            context.publish(Ok(Update::Production(batch)));
            return Ok(());
        }
        if site == GOVERNMENT_CHANGED {
            let command_stack = self
                .effects
                .last()
                .map(|&(stack, _)| stack)
                .or_else(|| self.tick.as_ref().map(|tick| tick.stack));
            let government = context
                .mode()
                .and_then(|mode| Government::read(game, regs, mode.hour, command_stack));
            context.publish(Ok(Update::Government(government)));
            return Ok(());
        }
        if site == COMBAT_REFRESH_ALL {
            self.combat.engagements.all(game, context.state, regs);
            return Ok(());
        }
        if site == SCORCH_RETURN {
            self.combat
                .damage
                .scorch(game, context.state, regs.r12 as usize, regs.rax as i64);
            return Ok(());
        }
        if site == BUILDING_LEVEL_NOTIFICATION {
            self.combat.map_events.notification(game, regs, context.state);
            return Ok(());
        }
        if self.tick.is_none() {
            return Err(io::Error::other(
                "native production outside an hourly update",
            ));
        }
        match site {
            HOURLY_SESSION_MODE => {
                if regs.rax as u32 == SKIP_HOURLY_SESSION_MODE {
                    events[0].retarget(self.normal[0])?;
                } else {
                    self.combat.begin(context);
                    events[0].execute(game, HOURLY_AIR_START)?;
                    events[2].execute(game, SCRIPT_BEFORE)?;
                }
            }
            HOURLY_AIR_START => self.combat.enter(context, events, regs, HOURLY_AIR_END)?,
            HOURLY_COMBAT_START => self
                .combat
                .enter(context, events, regs, HOURLY_COMBAT_END)?,
            HOURLY_AIR_END | HOURLY_COMBAT_END => {
                self.combat.hit(context, events, regs, site)?;
                let mode = context.mode().map_err(io::Error::other)?;
                let next = if site == HOURLY_AIR_END {
                    SCRIPT_ROSTER
                } else if mode.hour.rem_euclid(24) == 0 {
                    DAILY_RESISTANCE_ENTER
                } else {
                    HOURLY_RETIRE_ENTER
                };
                self.resume(context, events, Some(next))?;
                context.publish(Ok(Update::Check(mode)));
            }
            _ if self.combat.active() => self.combat.hit(context, events, regs, site)?,
            DAILY_RESISTANCE_ENTER => {
                if regs.rax != context.state as u64 {
                    return Err(io::Error::other("native resistance campaign changed"));
                }
                events[0].execute(game, DAILY_RESISTANCE_EXIT)?;
                events[1].execute(game, GARRISON_DAMAGE_BEFORE)?;
                events[2].execute(game, RESISTANCE_ACTIVITY)?;
            }
            GARRISON_DAMAGE_BEFORE => {
                self.combat
                    .losses
                    .before_garrison(game, regs, context.state);
                events[1].execute(game, GARRISON_DAMAGE_AFTER)?;
            }
            GARRISON_DAMAGE_AFTER => {
                self.combat.losses.after_garrison(game, regs);
                events[1].execute(game, GARRISON_DAMAGE_BEFORE)?;
            }
            RESISTANCE_ACTIVITY => {
                let caller = game
                    .pointer(regs.rsp as usize, 0)
                    .map_err(io::Error::other)?;
                if game.image.which(caller) != Some(RESISTANCE_ACTIVITY_RETURN)
                    || game.image.which(events[1].watch.address) != Some(GARRISON_DAMAGE_BEFORE)
                {
                    return Err(io::Error::other("unexpected native resistance activity"));
                }
                self.combat.map_events.resistance(game, regs, context.state);
                events[1].execute(game, BUILDING_DAMAGE_BEFORE)?;
                events[2].execute(game, RESISTANCE_ACTIVITY_RETURN)?;
            }
            RESISTANCE_ACTIVITY_RETURN => {
                if game.image.which(events[1].watch.address) != Some(BUILDING_DAMAGE_BEFORE) {
                    self.combat
                        .damage
                        .fail("resistance building damage did not finish");
                }
                events[1].execute(game, GARRISON_DAMAGE_BEFORE)?;
                events[2].execute(game, RESISTANCE_ACTIVITY)?;
            }
            DAILY_RESISTANCE_EXIT => {
                if game.image.which(events[1].watch.address) != Some(GARRISON_DAMAGE_BEFORE) {
                    self.combat
                        .losses
                        .fail_garrison("native garrison damage interrupted");
                }
                self.combat.map_events.occupation_observed =
                    game.image.which(events[2].watch.address) == Some(RESISTANCE_ACTIVITY);
                if !self.combat.map_events.occupation_observed {
                    self.combat.damage.fail("native resistance activity interrupted");
                }
                self.resume(context, events, Some(DAILY_COUNTRY_DISPATCH))?;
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
                self.countries = 1..count;
                self.resume(context, events, Some(self.next_producer()))?;
            }
            DAILY_PRODUCTION_COUNTRY => {
                if self.countries.next() != Some(regs.rbx) {
                    return Err(io::Error::other("native production country skipped"));
                }
                let country = regs.rdi as usize;
                if Self::active_country(game, country)? {
                    self.country = Some(country);
                    events[0].execute(game, PRODUCTION_ENTER)?;
                    events[2].execute(game, GOVERNMENT_CHANGED)?;
                } else {
                    context.publish(Ok(Update::Experience(Reset::skipped(game, country))));
                    if self.countries.is_empty() {
                        self.resume(context, events, Some(DAILY_MARKET_ENTER))?;
                    }
                }
            }
            DAILY_XP_RESET => {
                let country = self
                    .country
                    .take()
                    .ok_or_else(|| io::Error::other("native experience country missing"))?;
                let reset = Reset::read(game, regs.r15 as usize, country);
                self.resume(context, events, Some(self.next_producer()))?;
                context.publish(Ok(Update::Experience(reset)));
            }
            DAILY_MARKET_ENTER => {
                if self.market_stack.replace(regs.rsp).is_some() {
                    return Err(io::Error::other("nested native market pass"));
                }
                self.market.begin(game, context.state, regs);
                events[0].execute(game, DAILY_MARKET_EXIT)?;
                events[1].execute(game, MARKET_DELIVERY)?;
                events[2].execute(game, MARKET_PAYMENT)?;
            }
            MARKET_DELIVERY => self.market.delivery(game, regs),
            MARKET_PAYMENT => self.market.payment(game, regs),
            DAILY_MARKET_EXIT => {
                if self.market_stack.take() != Some(regs.rsp) {
                    return Err(io::Error::other("unexpected native market return"));
                }
                self.resume(context, events, Some(WEEKLY_BRANCH))?;
                context.publish(Ok(Update::Market(Box::new(std::mem::take(
                    &mut self.market,
                )))));
            }
            WEEKLY_BRANCH => {
                const CARRY_OR_ZERO: u64 = 1 | (1 << 6);
                if regs.eflags & CARRY_OR_ZERO == 0 {
                    self.combat.map_events.weekly_observed = true;
                    events[0].execute(game, HOURLY_RETIRE_ENTER)?;
                } else {
                    events[0].execute(game, WEEKLY_STATES_ENTER)?;
                }
            }
            WEEKLY_STATES_ENTER => {
                if regs.r15 != context.state as u64 {
                    return Err(io::Error::other("native weekly campaign changed"));
                }
                events[0].execute(game, WEEKLY_STATES_EXIT)?;
                events[1].execute(game, BUILDING_DAMAGE_BEFORE)?;
                events[2].execute(game, BUILDING_LEVEL_NOTIFICATION)?;
            }
            BUILDING_DAMAGE_BEFORE => {
                self.combat.damage.before(game, regs, context.state);
                events[1].execute(game, BUILDING_DAMAGE_AFTER)?;
            }
            BUILDING_DAMAGE_AFTER => {
                self.combat.damage.after(game, regs);
                events[1].execute(game, BUILDING_DAMAGE_BEFORE)?;
            }
            WEEKLY_STATES_EXIT => {
                if regs.r15 != context.state as u64 {
                    return Err(io::Error::other("unexpected native weekly state return"));
                }
                if game.image.which(events[1].watch.address) != Some(BUILDING_DAMAGE_BEFORE) {
                    self.combat
                        .damage
                        .fail("weekly building damage did not finish");
                    self.combat.map_events.interrupted();
                }
                self.combat.map_events.weekly_observed =
                    game.image.which(events[2].watch.address) == Some(BUILDING_LEVEL_NOTIFICATION);
                self.resume(context, events, Some(HOURLY_RETIRE_ENTER))?;
            }
            HOURLY_RETIRE_ENTER => {
                if regs.rdi != context.state as u64
                    || self.retirement_stack.replace(regs.rsp).is_some()
                {
                    return Err(io::Error::other("unexpected native retirement pass"));
                }
                events[0].execute(game, HOURLY_RETIRE_EXIT)?;
                events[2].execute(game, DEFERRED_DELETE)?;
            }
            DEFERRED_DELETE => {
                self.combat.losses.death_before(game, regs, context.state);
                events[2].execute(game, DEFERRED_DELETED)?;
            }
            DEFERRED_DELETED => {
                self.combat.losses.death_after(game, regs);
                events[2].execute(game, DEFERRED_DELETE)?;
            }
            HOURLY_RETIRE_EXIT => {
                if self.retirement_stack.take() != Some(regs.rsp)
                    || regs.r14 != context.state as u64
                {
                    return Err(io::Error::other("unexpected native retirement return"));
                }
                if game.image.which(events[2].watch.address) != Some(DEFERRED_DELETE) {
                    self.combat
                        .losses
                        .fail_death("native deferred removal interrupted");
                }
                self.resume(context, events, None)?;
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
                self.combat.damage.repair_finish(game);
                self.batch.construction(game, regs, site);
                Self::sites(game, events, CONSTRUCTION)?;
            }
            BUILDING_SPEND | LINKED_COMPLETION | RAIL_PROGRESS => {
                if site == BUILDING_SPEND {
                    self.combat
                        .damage
                        .repair_start(game, regs.rdi as usize, context.state);
                }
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
            _ => self.hourly_country(context, events, regs, site)?,
        }
        Ok(())
    }
}
