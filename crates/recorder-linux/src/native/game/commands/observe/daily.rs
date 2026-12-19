mod countries;

use super::{Context, Event, Game, Update, combat::Combat};
use crate::native::game::{
    COUNTRY, COUNTRY_PRODUCTION, CURRENT_DATE, TICK_BUSY,
    buildings::construction::BUILDING_LINE,
    destruction,
    experience::Reset,
    intel::completions,
    map_events,
    market::events::Batch as Market,
    politics::power::{Government, PowerBatch, Writers},
    production::deliveries::Batch,
    progress::awards::FuelBatch,
    strikes,
};
use engine_native::ccountry;
use engine_sites::{
    Rva,
    linux::{
        BUILDING_DAMAGE_AFTER, BUILDING_DAMAGE_BEFORE, BUILDING_RESET, BUILDING_SPEND,
        COMBAT_REFRESH_ALL, CONSTRUCTION_END, CONSTRUCTION_LINE, CONSTRUCTION_RESULT,
        CONSTRUCTION_START, DAILY_COUNTRY_DISPATCH, DAILY_MARKET_ENTER, DAILY_MARKET_EXIT,
        DAILY_PP_CALCULATE, DAILY_PP_MIO_PRODUCTION, DAILY_PP_MIO_RESEARCH, DAILY_PP_MODIFIER,
        DAILY_PP_RATE, DAILY_PP_RELATION, DAILY_PRODUCTION_COUNTRY, DAILY_PRODUCTION_ROSTER,
        DAILY_RESISTANCE_ENTER, DAILY_RESISTANCE_EXIT, DAILY_XP_RESET, GARRISON_DAMAGE_AFTER,
        GARRISON_DAMAGE_BEFORE, GOVERNMENT_CHANGED, HOURLY_AIR_END, HOURLY_AIR_START,
        HOURLY_COMBAT_END, HOURLY_COMBAT_START, HOURLY_SESSION_MODE, LINKED_COMPLETION,
        MARKET_DELIVERY, MARKET_PAYMENT, PRODUCTION_CREDIT, PRODUCTION_DELIVERY, PRODUCTION_ENTER,
        PRODUCTION_EXIT, PRODUCTION_ROCKET, RAIL_PROGRESS, RESISTANCE_ACTIVITY,
        RESISTANCE_ACTIVITY_RETURN, SCORCH_RETURN, SCRIPT_ROSTER, WEEKLY_BRANCH,
        WEEKLY_STATES_ENTER, WEEKLY_STATES_EXIT, power,
    },
};

use std::io;

pub(super) struct Schedule {
    tick: Option<Tick>,
    effects: Vec<(u64, Event)>,
    dispatched: bool,
    produced: bool,
    countries: std::ops::Range<u64>,
    country: Option<usize>,
    batch: Batch,
    combat: Combat,
    pub(super) map_events: map_events::Batch,
    fuel: FuelBatch,
    attrition: destruction::Batch,
    attrition_targets: std::vec::IntoIter<usize>,
    operations: completions::Batch,
    instances: std::ops::Range<u64>,
    strikes: strikes::Batch,
    strike_stack: Option<u64>,
    market: Market,
    market_stack: Option<u64>,
    power: PowerBatch,
    writers: Writers,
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
    pub(super) fn new() -> Self {
        Self {
            tick: None,
            effects: Vec::new(),
            dispatched: false,
            produced: false,
            countries: 0..0,
            country: None,
            batch: Batch::default(),
            combat: Combat::default(),
            map_events: map_events::Batch::default(),
            fuel: FuelBatch::default(),
            attrition: destruction::Batch::default(),
            attrition_targets: Default::default(),
            operations: completions::Batch::default(),
            instances: 0..0,
            strikes: strikes::Batch::default(),
            strike_stack: None,
            market: Market::default(),
            market_stack: None,
            power: PowerBatch::default(),
            writers: Writers::default(),
        }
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
        if let Update::Command(command) = update
            && !command.hourly
        {
            self.effects.push((rsp, events[2]));
            if let Some(target) = command.controller_change {
                self.combat.engagements.controller(target);
                events[2].execute(&context.game, COMBAT_REFRESH_ALL)?;
            } else if command.scorch {
                events[2].execute(&context.game, SCORCH_RETURN)?;
            } else {
                events[2].clear();
            }
        } else if matches!(update, Update::Executed(_, _))
            && self.effects.last().is_some_and(|&(stack, _)| stack == rsp)
        {
            let (_, watch) = self.effects.pop().unwrap();
            events[2] = watch;
        }
        match update {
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
                if !self.writers.settled() {
                    context.publish(Ok(Update::Charge(Err("unfinished native power writer"))));
                }
                self.combat.publish(context);
                context.publish(Ok(Update::MapEvents(std::mem::take(&mut self.map_events))));
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }

    fn missed(&self, context: &mut Context, dispatched: bool) {
        let mut batch = Batch::default();
        batch.fail("native daily production update was not observed");
        context.publish(Ok(Update::Production(Box::new(batch))));
        let mut power = Box::<PowerBatch>::default();
        power.fail("native daily power update was not observed");
        context.publish(Ok(Update::Power(power)));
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
        events.fill(Event::default());
        if let Some(site) = next {
            events[0].execute(game, site)?;
        }
        events[3].execute(game, BUILDING_RESET)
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
            DAILY_PP_RATE => {
                self.resume(context, events, Some(DAILY_XP_RESET))?;
                context.publish(Ok(Update::Power(Box::new(std::mem::take(&mut self.power)))));
            }
            _ => return Err(io::Error::other("unexpected native power update site")),
        }
        Ok(())
    }

    pub(super) fn power_scope(
        &mut self,
        context: &mut Context,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) {
        if let Err(reason) = self.writers.scope(&context.game, regs, site) {
            context.publish(Ok(Update::Charge(Err(reason))));
        }
    }

    pub(super) fn power_writer(
        &mut self,
        context: &mut Context,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        let hour = game
            .field(context.state, CURRENT_DATE + 8)
            .map_err(io::Error::other)?;
        if site == GOVERNMENT_CHANGED {
            let command_stack = self
                .effects
                .last()
                .map(|&(stack, _)| stack)
                .or_else(|| self.tick.as_ref().map(|tick| tick.stack));
            let government =
                Government::read(game, regs, hour, command_stack, self.writers.decision());
            context.publish(Ok(Update::Government(government)));
        } else {
            if site == power::CLEAR_POLITICS
                && game.image.which(
                    game.pointer(regs.rsp as usize, 0)
                        .map_err(io::Error::other)?,
                ) == Some(power::DESTROY_STATUS)
            {
                return Ok(());
            }
            if matches!(
                site,
                power::CLEAR_POLITICS
                    | power::SETUP_PARTY
                    | power::FALLBACK_PARTY
                    | power::LOAD_PARTY
            ) {
                let change = Government::setup(game, regs, hour, site);
                context.publish(Ok(Update::Government(change)));
                if site != power::CLEAR_POLITICS {
                    return Ok(());
                }
            }
            if let Some(charge) = self
                .writers
                .hit(&context.game, regs, hour, site)
                .transpose()
            {
                context.publish(Ok(Update::Charge(charge)));
            }
        }
        Ok(())
    }

    pub(super) fn hit(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        if site == BUILDING_RESET {
            context.mode().map_err(io::Error::other)?;
            let mut batch = Box::<Batch>::default();
            batch.construction(game, regs, site);
            context.publish(Ok(Update::Production(batch)));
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
        if self.tick.is_none() {
            return Err(io::Error::other(
                "native production outside an hourly update",
            ));
        }
        match site {
            HOURLY_SESSION_MODE => {
                if regs.rax as u32 == SKIP_HOURLY_SESSION_MODE {
                    events[0].clear();
                } else {
                    self.combat.begin(context);
                    events[0].execute(game, HOURLY_AIR_START)?;
                    events[2].clear();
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
                    Some(SCRIPT_ROSTER)
                } else if mode.hour.rem_euclid(24) == 0 {
                    Some(DAILY_RESISTANCE_ENTER)
                } else {
                    None
                };
                self.resume(context, events, next)?;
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
                    || events[1].site != Some(GARRISON_DAMAGE_BEFORE)
                {
                    return Err(io::Error::other("unexpected native resistance activity"));
                }
                events[1].execute(game, BUILDING_DAMAGE_BEFORE)?;
                events[2].execute(game, RESISTANCE_ACTIVITY_RETURN)?;
            }
            RESISTANCE_ACTIVITY_RETURN => {
                if events[1].site != Some(BUILDING_DAMAGE_BEFORE) {
                    self.combat
                        .damage
                        .fail("resistance building damage did not finish");
                }
                events[1].execute(game, GARRISON_DAMAGE_BEFORE)?;
                events[2].execute(game, RESISTANCE_ACTIVITY)?;
            }
            DAILY_RESISTANCE_EXIT => {
                if events[1].site != Some(GARRISON_DAMAGE_BEFORE) {
                    self.combat
                        .losses
                        .fail_garrison("native garrison damage interrupted");
                }
                if events[2].site != Some(RESISTANCE_ACTIVITY) {
                    self.combat
                        .damage
                        .fail("native resistance activity interrupted");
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
                    self.resume(context, events, None)?;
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
                if events[1].site != Some(BUILDING_DAMAGE_BEFORE) {
                    self.combat
                        .damage
                        .fail("weekly building damage did not finish");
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
            | DAILY_PP_RATE => self.power(context, events, regs, site)?,
            _ => self.hourly_country(context, events, regs, site)?,
        }
        Ok(())
    }
}
