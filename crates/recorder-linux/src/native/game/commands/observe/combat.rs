use super::{Context, Event, Update};
use crate::native::game::{
    Game,
    air::{AIR_MANAGER, AirLosses, BuildingDamage},
    destruction,
    land::{
        LandResults,
        combat::{BORDER, LAND, NAVAL, engagements::Engagements},
    },
    map_events,
    naval::sources::NavalResults,
};
use engine_sites::{
    Rva,
    linux::{
        AIR_LOSS_AFTER, AIR_LOSS_BEFORE, AIR_MISSION_BRANCH, AIR_MISSION_END, AIR_MISSIONS_BEGIN,
        ARMY_EXIT_AFTER, ARMY_EXIT_BEFORE, ARMY_LOSS_AFTER, ARMY_LOSS_BEFORE, ARMY_SIDE_EXIT,
        ARMY_SIDE_REMOVED, ARMY_WIPE, ARMY_WIPE_DELETE, ARMY_WIPE_DELETED, ARMY_WIPE_RETURN,
        BORDER_TERMINATION_RESULT, BUILDING_DAMAGE_AFTER, BUILDING_DAMAGE_BEFORE,
        BUILDING_LEVEL_NOTIFICATION, COMBAT_ATTACK, COMBAT_ATTACK_RETURN, COMBAT_FINALIZE,
        COMBAT_JOIN_BEGIN, COMBAT_JOIN_END, COMBAT_JOIN_PREVIOUS, COMBAT_OVERRUN_START,
        COMBAT_REENTRY_END, COMBAT_REENTRY_QUEUE, COMBAT_SIDE_REFRESH, COMBAT_TERMINATION_CHECK,
        COMBAT_TERMINATION_END, COMBAT_TERMINATION_RESULT, COMBAT_UPDATE_END, FAKE_DIVISION_REVEAL,
        GENERAL_CAPTURE, HOURLY_AIR_END, HOURLY_COMBAT_END, LAND_ATTACK_BEGIN, LAND_ATTACK_END,
        LAND_CHECK_UNITS, LAND_COMBAT_OPENED, LAND_HIT, LAND_WITHDRAWALS, NAVAL_AA_BEGIN,
        NAVAL_AA_END, NAVAL_AIR_END, NAVAL_COMBAT_RETURN, NAVAL_RESULT_FINISH, NAVAL_RESULT_SELECT,
        NAVAL_STRIKE_FINALIZE, NAVAL_STRIKE_ROSTER, PARADROP_BEGIN, PARADROP_DAMAGE,
        PARADROP_DAMAGED, PARADROP_LANDING, RAILWAY_GUN_OVERRUN, STRIKE_AA_BEGIN, STRIKE_AA_END,
        STRIKE_BUILDING_BRANCH, STRIKE_END, STRIKE_NAVAL_BRANCH, STRIKE_RESOLVED,
        STRIKE_TARGET_BRANCH, TRANSPORT_DAMAGE_AFTER, TRANSPORT_DAMAGE_BEFORE, WING_REMOVAL_AFTER,
        WING_REMOVAL_BEFORE,
    },
};
use std::io;

#[derive(Default)]
pub(super) struct Combat {
    air: AirLosses,
    naval: NavalResults,
    pub(super) damage: BuildingDamage,
    pub(super) map_events: map_events::Batch,
    pub(super) land: LandResults,
    pub(super) engagements: Engagements,
    pub(super) losses: destruction::Combat,
    exit_resume: Option<Rva>,
    army_exits: bool,
    stack: Option<u64>,
    mission: Option<u64>,
    inner: Option<u64>,
    land_attack: Option<u64>,
    naval_attack: Option<u64>,
}

impl Combat {
    pub(super) fn active(&self) -> bool {
        self.stack.is_some()
    }

    pub(super) fn begin(&mut self, context: &Context) {
        self.map_events.begin(&context.game);
        self.naval.begin(&context.game, context.state);
        self.land.begin(&context.game, context.state);
    }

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
        events[1].execute(&context.game, AIR_LOSS_BEFORE)?;
        if end == HOURLY_COMBAT_END {
            self.engagements.begin(&context.game, context.state, regs);
            self.land.begin_hits();
            events[0].execute(&context.game, COMBAT_UPDATE_END)?;
            return events[2].execute(&context.game, COMBAT_ATTACK);
        }
        let game = &context.game;
        if game
            .pointer(context.state, AIR_MANAGER)
            .map_err(io::Error::other)?
            != 0
        {
            events[0].execute(game, AIR_MISSIONS_BEGIN)?;
            return events[2].execute(game, WING_REMOVAL_BEFORE);
        }
        Self::outer(game, events, end)
    }

    fn attack(
        &mut self,
        game: &Game,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        match site {
            COMBAT_ATTACK => {
                if self.inner.replace(regs.rsp).is_some() || regs.rdi != regs.rbx {
                    return Err(io::Error::other("unexpected native combat attack"));
                }
                let start = match game.image.which(regs.rax as usize) {
                    Some(LAND | BORDER) => LAND_WITHDRAWALS,
                    Some(NAVAL) => {
                        events[1].execute(game, TRANSPORT_DAMAGE_BEFORE)?;
                        NAVAL_AA_BEGIN
                    }
                    _ => {
                        self.land.hit_failure("unknown native combat attack class");
                        BUILDING_DAMAGE_BEFORE
                    }
                };
                events[0].execute(game, COMBAT_ATTACK_RETURN)?;
                events[2].execute(game, start)?;
            }
            LAND_WITHDRAWALS => {
                if self.land_attack.replace(regs.rsp).is_some() {
                    return Err(io::Error::other("nested native land attack"));
                }
                self.army_exits = true;
                events[0].execute(game, LAND_CHECK_UNITS)?;
                events[1].execute(game, ARMY_EXIT_BEFORE)?;
                events[2].execute(game, ARMY_WIPE)?;
            }
            LAND_CHECK_UNITS => {
                if self.land_attack != Some(regs.rsp) {
                    return Err(io::Error::other("unexpected native withdrawal stack"));
                }
                self.finish_exits(game, events)?;
                events[0].execute(game, LAND_ATTACK_BEGIN)?;
                events[1].execute(game, ARMY_EXIT_BEFORE)?;
                events[2].execute(game, COMBAT_SIDE_REFRESH)?;
            }
            LAND_ATTACK_BEGIN => {
                if self.land_attack != Some(regs.rsp) {
                    return Err(io::Error::other("unexpected native land attack stack"));
                }
                self.finish_exits(game, events)?;
                events[0].execute(game, LAND_ATTACK_END)?;
                events[1].execute(game, LAND_HIT)?;
                events[2].execute(game, BUILDING_DAMAGE_BEFORE)?;
            }
            LAND_HIT => self.land.hit(game, regs),
            LAND_ATTACK_END => {
                if self.land_attack.take() != Some(regs.rsp)
                    || game.image.which(events[1].watch.address) != Some(LAND_HIT)
                    || game.image.which(events[2].watch.address) != Some(BUILDING_DAMAGE_BEFORE)
                {
                    return Err(io::Error::other("native land attack did not finish"));
                }
                events[0].execute(game, COMBAT_ATTACK_RETURN)?;
                events[1].execute(game, AIR_LOSS_BEFORE)?;
                events[2].execute(game, LAND_WITHDRAWALS)?;
            }
            NAVAL_AA_BEGIN => {
                if self.naval_attack.replace(regs.rsp).is_some() {
                    return Err(io::Error::other("nested native naval air attack"));
                }
                events[0].execute(game, NAVAL_AA_END)?;
                self.finish_transport(game, events)?;
                events[2].execute(game, WING_REMOVAL_BEFORE)?;
            }
            NAVAL_AA_END => {
                self.finish_air_removals(game, events);
                events[0].execute(game, NAVAL_AIR_END)?;
                if game.image.which(events[1].watch.address) != Some(AIR_LOSS_BEFORE) {
                    self.air.fail("native naval AA history interrupted");
                }
                events[1].execute(game, TRANSPORT_DAMAGE_BEFORE)?;
                events[2].execute(game, BUILDING_DAMAGE_BEFORE)?;
            }
            NAVAL_AIR_END => {
                if self.naval_attack.take() != Some(regs.rsp)
                    || game.image.which(events[2].watch.address) != Some(BUILDING_DAMAGE_BEFORE)
                {
                    return Err(io::Error::other("native naval air attack did not finish"));
                }
                let end = if self.mission.is_some() {
                    NAVAL_STRIKE_FINALIZE
                } else {
                    COMBAT_ATTACK_RETURN
                };
                events[0].execute(game, end)?;
                events[2].execute(game, NAVAL_AA_BEGIN)?;
            }
            COMBAT_ATTACK_RETURN => {
                self.finish_transport(game, events)?;
                if self.inner.take() != Some(regs.rsp)
                    || game.image.which(events[1].watch.address) != Some(AIR_LOSS_BEFORE)
                    || !matches!(
                        game.image.which(events[2].watch.address),
                        Some(LAND_WITHDRAWALS | NAVAL_AA_BEGIN | BUILDING_DAMAGE_BEFORE)
                    )
                {
                    return Err(io::Error::other("native combat attack did not finish"));
                }
                events[0].execute(game, COMBAT_UPDATE_END)?;
                events[2].execute(game, COMBAT_ATTACK)?;
            }
            _ => return Err(io::Error::other("unexpected native combat attack site")),
        }
        Ok(())
    }

    fn finish_transport(&mut self, game: &Game, events: &mut [Event; 4]) -> io::Result<()> {
        match game.image.which(events[1].watch.address) {
            Some(TRANSPORT_DAMAGE_AFTER) => self.losses.fail("native transport damage interrupted"),
            Some(TRANSPORT_DAMAGE_BEFORE) => {}
            _ => return Ok(()),
        }
        events[1].execute(game, AIR_LOSS_BEFORE)
    }

    fn outer(game: &Game, events: &mut [Event; 4], end: Rva) -> io::Result<()> {
        let start = match end {
            HOURLY_AIR_END => AIR_MISSION_BRANCH,
            AIR_MISSION_END => STRIKE_AA_BEGIN,
            _ => COMBAT_TERMINATION_CHECK,
        };
        events[0].execute(game, end)?;
        events[2].execute(game, start)
    }

    fn restore(
        &mut self,
        game: &Game,
        events: &mut [Event; 4],
        stack: u64,
        end: Rva,
    ) -> io::Result<()> {
        if self.inner.take() != Some(stack) {
            return Err(io::Error::other(
                "unexpected native combat subroutine return",
            ));
        }
        if game.image.which(events[2].watch.address) == Some(BUILDING_DAMAGE_AFTER) {
            self.damage
                .fail("native building damage update did not finish");
            self.map_events.interrupted();
            events[1].execute(game, AIR_LOSS_BEFORE)?;
        }
        if self.naval.pending() {
            self.naval
                .fail("native naval result observation did not finish");
        }
        if self.land.pending() {
            self.land
                .fail("native land result observation did not finish");
        }
        self.finish_exits(game, events)?;
        self.finish_transport(game, events)?;
        Self::outer(game, events, end)
    }

    fn finish_exits(&mut self, game: &Game, events: &mut [Event; 4]) -> io::Result<()> {
        if self.exit_resume.take().is_some() {
            self.land.edge_failure("native army exit did not finish");
            self.losses.fail("native combat removal interrupted");
        }
        if self.army_exits {
            if game.image.which(events[2].watch.address) == Some(ARMY_SIDE_REMOVED) {
                self.engagements
                    .fail("native combat side removal interrupted");
            }
            if matches!(
                game.image.which(events[2].watch.address),
                Some(ARMY_WIPE_DELETE | ARMY_WIPE_DELETED | ARMY_WIPE_RETURN)
            ) {
                self.losses
                    .fail_death("native combat retirement interrupted");
                self.land
                    .edge_failure("native combat retirement interrupted");
            }
            self.army_exits = false;
            events[1].execute(game, AIR_LOSS_BEFORE)?;
        }
        Ok(())
    }

    fn army_exit(
        &mut self,
        context: &Context,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let game = &context.game;
        match site {
            ARMY_EXIT_BEFORE => {
                let resume = game
                    .image
                    .which(events[2].watch.address)
                    .ok_or_else(|| io::Error::other("native army exit interrupted unknown site"))?;
                self.exit_resume = Some(resume);
                self.land.exit_before(game, regs);
                events[1].execute(game, ARMY_EXIT_AFTER)?;
                events[2].execute(game, ARMY_LOSS_BEFORE)?;
            }
            ARMY_LOSS_BEFORE => {
                self.losses.before_combat(game, regs);
                events[2].execute(game, ARMY_LOSS_AFTER)?;
            }
            ARMY_LOSS_AFTER => {
                self.losses.after(game, regs);
                events[2].execute(game, ARMY_LOSS_BEFORE)?;
            }
            ARMY_EXIT_AFTER => {
                if game.image.which(events[2].watch.address) != Some(ARMY_LOSS_BEFORE) {
                    self.losses.fail("native combat removal interrupted");
                }
                let resume = self
                    .exit_resume
                    .take()
                    .ok_or_else(|| io::Error::other("native army exit without a matching entry"))?;
                self.land.exit_after(game, regs);
                let caller = game
                    .pointer(regs.rsp as usize, 0)
                    .map_err(io::Error::other)?;
                if game.image.which(caller) == Some(ARMY_SIDE_EXIT) && resume == ARMY_WIPE {
                    events[1].execute(game, COMBAT_SIDE_REFRESH)?;
                    return events[2].execute(game, ARMY_SIDE_REMOVED);
                }
                events[1].execute(game, ARMY_EXIT_BEFORE)?;
                events[2].execute(game, resume)?;
            }
            ARMY_SIDE_REMOVED => {
                events[1].execute(game, ARMY_EXIT_BEFORE)?;
                events[2].execute(game, ARMY_WIPE)?;
            }
            ARMY_WIPE => {
                self.land.wipe(game, regs);
                events[2].execute(game, ARMY_WIPE_DELETE)?;
            }
            ARMY_WIPE_DELETE => {
                self.losses.death_before(game, regs, context.state);
                events[2].execute(game, ARMY_WIPE_DELETED)?;
            }
            ARMY_WIPE_DELETED => {
                self.losses.death_after(game, regs);
                events[2].execute(game, ARMY_WIPE_RETURN)?;
            }
            ARMY_WIPE_RETURN => events[2].execute(game, ARMY_WIPE)?,
            _ => return Err(io::Error::other("unexpected native army exit site")),
        }
        Ok(())
    }

    fn finish_air_removals(&mut self, game: &Game, events: &[Event; 4]) {
        if game.image.which(events[2].watch.address) != Some(WING_REMOVAL_BEFORE) {
            self.losses
                .fail_air("native air equipment removal interrupted");
        }
    }

    fn strike(
        &mut self,
        game: &Game,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        let yes = regs.rax as u8 != 0;
        let next = match site {
            STRIKE_AA_BEGIN => {
                self.inner = Some(regs.rsp);
                events[0].execute(game, STRIKE_AA_END)?;
                WING_REMOVAL_BEFORE
            }
            STRIKE_AA_END => {
                self.finish_air_removals(game, events);
                events[0].execute(game, STRIKE_END)?;
                STRIKE_BUILDING_BRANCH
            }
            STRIKE_BUILDING_BRANCH => {
                events[0].execute(game, STRIKE_RESOLVED)?;
                if yes {
                    BUILDING_DAMAGE_BEFORE
                } else {
                    STRIKE_NAVAL_BRANCH
                }
            }
            STRIKE_NAVAL_BRANCH => {
                if yes {
                    NAVAL_STRIKE_ROSTER
                } else {
                    STRIKE_TARGET_BRANCH
                }
            }
            STRIKE_TARGET_BRANCH => {
                if yes {
                    BUILDING_DAMAGE_BEFORE
                } else {
                    NAVAL_STRIKE_ROSTER
                }
            }
            STRIKE_RESOLVED => {
                self.finish_transport(game, events)?;
                if game.image.which(events[2].watch.address) == Some(BUILDING_DAMAGE_AFTER) {
                    self.damage
                        .fail("native strike damage update did not finish");
                    self.map_events.interrupted();
                    events[1].execute(game, AIR_LOSS_BEFORE)?;
                }
                events[0].execute(game, STRIKE_END)?;
                WING_REMOVAL_BEFORE
            }
            STRIKE_END => {
                if game.image.which(events[2].watch.address) != Some(STRIKE_BUILDING_BRANCH) {
                    self.finish_air_removals(game, events);
                }
                return self.restore(game, events, regs.rsp, AIR_MISSION_END);
            }
            _ => return Err(io::Error::other("unexpected native strike type")),
        };
        events[2].execute(game, next)
    }

    fn termination(
        &mut self,
        game: &Game,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        if site == COMBAT_TERMINATION_END
            || (site == COMBAT_TERMINATION_RESULT && regs.rax as u8 == 0)
        {
            return self.restore(game, events, regs.rsp, COMBAT_REENTRY_QUEUE);
        }
        let object = regs.rbx as usize;
        let vtable = game.pointer(object, 0).map_err(io::Error::other)?;
        let class = game.image.which(vtable);
        let land = match class {
            Some(LAND | BORDER) => true,
            Some(NAVAL) => false,
            _ => return Err(io::Error::other("unknown native combat termination class")),
        };
        if site == COMBAT_TERMINATION_CHECK {
            self.inner = Some(regs.rsp);
            if land {
                self.land.prepare(game, regs);
            }
            if regs.rcx as u8 == 0 {
                events[0].execute(game, COMBAT_TERMINATION_RESULT)?;
                if land {
                    self.army_exits = true;
                    events[1].execute(game, ARMY_EXIT_BEFORE)?;
                    return events[2].execute(game, ARMY_WIPE);
                }
                return events[2].execute(game, COMBAT_SIDE_REFRESH);
            }
        }
        self.finish_exits(game, events)?;
        events[0].execute(game, COMBAT_TERMINATION_END)?;
        if land {
            events[2].execute(game, COMBAT_FINALIZE)
        } else {
            events[1].execute(game, TRANSPORT_DAMAGE_BEFORE)?;
            events[2].execute(game, NAVAL_RESULT_SELECT)
        }
    }

    fn reentry(
        &mut self,
        game: &Game,
        events: &mut [Event; 4],
        regs: &libc::user_regs_struct,
        site: Rva,
    ) -> io::Result<()> {
        match site {
            COMBAT_REENTRY_QUEUE => {
                if self.stack != regs.rbp.checked_add(16) || self.inner.is_some() {
                    return Err(io::Error::other("unexpected native combat reentry queue"));
                }
                if game.image.which(events[1].watch.address) != Some(AIR_LOSS_BEFORE) {
                    self.air
                        .fail("native combat air loss observation did not finish");
                }
                if regs.r15 == 0 {
                    return events[0].execute(game, HOURLY_COMBAT_END);
                }
            }
            COMBAT_JOIN_BEGIN => {
                self.inner = Some(regs.rsp);
                if regs.rax as u8 != 0 {
                    events[0].execute(game, COMBAT_REENTRY_END)?;
                    return events[2].execute(game, COMBAT_OVERRUN_START);
                }
                events[0].execute(game, COMBAT_JOIN_PREVIOUS)?;
                return events[2].execute(game, COMBAT_SIDE_REFRESH);
            }
            COMBAT_JOIN_PREVIOUS | COMBAT_JOIN_END | COMBAT_REENTRY_END
                if self.inner.is_some_and(|stack| regs.rsp < stack) =>
            {
                return Ok(());
            }
            COMBAT_JOIN_PREVIOUS if self.inner == Some(regs.rsp) => {
                if game.image.which(events[1].watch.address) == Some(LAND_COMBAT_OPENED) {
                    self.land
                        .edge_failure("native combat reentry opening did not finish");
                    self.engagements
                        .fail("native combat reentry refresh interrupted");
                }
                events[0].execute(game, COMBAT_JOIN_END)?;
                return events[1].execute(game, ARMY_EXIT_BEFORE);
            }
            COMBAT_JOIN_END if self.inner == Some(regs.rsp) => {
                self.finish_exits(game, events)?;
                events[0].execute(game, COMBAT_REENTRY_END)?;
                events[1].execute(game, FAKE_DIVISION_REVEAL)?;
                return events[2].execute(game, COMBAT_OVERRUN_START);
            }
            COMBAT_OVERRUN_START if self.inner == Some(regs.rsp) => {
                events[1].execute(game, GENERAL_CAPTURE)?;
                return events[2].execute(game, RAILWAY_GUN_OVERRUN);
            }
            COMBAT_REENTRY_END if self.inner == Some(regs.rsp) => self.inner = None,
            _ => return Err(io::Error::other("unexpected native combat reentry return")),
        }
        events[0].execute(game, HOURLY_COMBAT_END)?;
        events[1].execute(game, FAKE_DIVISION_REVEAL)?;
        events[2].execute(game, COMBAT_JOIN_BEGIN)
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
            AIR_MISSIONS_BEGIN => {
                if self.stack != regs.rbp.checked_add(16) {
                    return Err(io::Error::other("unexpected native air mission pass"));
                }
                self.finish_air_removals(game, events);
                Self::outer(game, events, HOURLY_AIR_END)?;
            }
            AIR_MISSION_BRANCH => {
                const PARADROP: u8 = 0x40;
                if self.mission.replace(regs.rsp).is_some() {
                    return Err(io::Error::other("nested native air mission"));
                }
                events[0].execute(game, AIR_MISSION_END)?;
                let next = if regs.rcx as u8 & PARADROP != 0 {
                    PARADROP_BEGIN
                } else {
                    STRIKE_AA_BEGIN
                };
                events[2].execute(game, next)?;
            }
            PARADROP_BEGIN => {
                events[0].execute(game, PARADROP_LANDING)?;
                events[2].execute(game, PARADROP_DAMAGE)?;
            }
            PARADROP_DAMAGE => {
                self.losses.before_paradrop(game, regs);
                events[2].execute(game, PARADROP_DAMAGED)?;
            }
            PARADROP_DAMAGED => {
                self.losses.after(game, regs);
                events[2].execute(game, PARADROP_DAMAGE)?;
            }
            PARADROP_LANDING => {
                if game.image.which(events[2].watch.address) != Some(PARADROP_DAMAGE) {
                    self.losses.fail("native paradrop damage interrupted");
                }
                self.map_events.landing(game, regs, context.state);
                events[0].execute(game, AIR_MISSION_END)?;
                events[2].execute(game, PARADROP_BEGIN)?;
            }
            AIR_MISSION_END => {
                if self.mission.take() != Some(regs.rsp) || self.inner.is_some() {
                    return Err(io::Error::other("unexpected native air mission return"));
                }
                Self::outer(game, events, HOURLY_AIR_END)?;
            }
            COMBAT_ATTACK | COMBAT_ATTACK_RETURN | LAND_WITHDRAWALS | LAND_CHECK_UNITS
            | LAND_ATTACK_BEGIN | LAND_HIT | LAND_ATTACK_END | NAVAL_AA_BEGIN | NAVAL_AA_END
            | NAVAL_AIR_END => {
                self.attack(game, events, regs, site)?;
            }
            COMBAT_UPDATE_END => {
                if self.stack != regs.rbp.checked_add(16)
                    || game.image.which(events[2].watch.address) != Some(COMBAT_ATTACK)
                {
                    return Err(io::Error::other("native combat damage pass did not finish"));
                }
                self.map_events.combat_observed = true;
                Self::outer(game, events, COMBAT_REENTRY_QUEUE)?;
            }
            COMBAT_REENTRY_QUEUE | COMBAT_JOIN_BEGIN | COMBAT_JOIN_PREVIOUS | COMBAT_JOIN_END
            | COMBAT_OVERRUN_START | COMBAT_REENTRY_END => {
                self.reentry(game, events, regs, site)?;
            }
            GENERAL_CAPTURE => self.map_events.capture(game, regs, context.state),
            FAKE_DIVISION_REVEAL | RAILWAY_GUN_OVERRUN => {
                self.map_events.unit(game, regs, context.state, site);
            }
            STRIKE_AA_BEGIN
            | STRIKE_AA_END
            | STRIKE_BUILDING_BRANCH
            | STRIKE_NAVAL_BRANCH
            | STRIKE_TARGET_BRANCH
            | STRIKE_RESOLVED
            | STRIKE_END => {
                self.strike(game, events, regs, site)?;
            }
            COMBAT_TERMINATION_CHECK | COMBAT_TERMINATION_RESULT | COMBAT_TERMINATION_END => {
                self.termination(game, events, regs, site)?;
            }
            COMBAT_SIDE_REFRESH => {
                if self.engagements.refresh(game, context.state, regs)
                    && game.image.which(events[0].watch.address) == Some(COMBAT_JOIN_PREVIOUS)
                {
                    events[1].execute(game, LAND_COMBAT_OPENED)?;
                }
            }
            LAND_COMBAT_OPENED => {
                self.land.opening(game, regs);
                events[1].execute(game, FAKE_DIVISION_REVEAL)?;
            }
            ARMY_EXIT_BEFORE | ARMY_EXIT_AFTER | ARMY_LOSS_BEFORE | ARMY_LOSS_AFTER
            | ARMY_SIDE_REMOVED | ARMY_WIPE | ARMY_WIPE_DELETE | ARMY_WIPE_DELETED
            | ARMY_WIPE_RETURN => {
                self.army_exit(context, events, regs, site)?;
            }
            COMBAT_FINALIZE => {
                self.land.before(game, regs);
                let vtable = game
                    .pointer(regs.rbx as usize, 0)
                    .map_err(io::Error::other)?;
                if game.image.which(vtable) == Some(LAND) {
                    self.army_exits = true;
                    events[1].execute(game, ARMY_EXIT_BEFORE)?;
                }
                let next = if self.land.border_pending() {
                    BORDER_TERMINATION_RESULT
                } else {
                    NAVAL_COMBAT_RETURN
                };
                events[2].execute(game, next)?;
            }
            BORDER_TERMINATION_RESULT => {
                self.land.border(game, regs);
                events[2].execute(game, NAVAL_COMBAT_RETURN)?;
            }
            NAVAL_COMBAT_RETURN => {
                self.finish_exits(game, events)?;
                self.land.after(game, regs);
                events[2].execute(game, COMBAT_FINALIZE)?;
            }
            AIR_LOSS_BEFORE => {
                self.air.before(game, regs, context.state);
                self.losses.cas(game, regs);
                events[1].execute(game, AIR_LOSS_AFTER)?;
            }
            AIR_LOSS_AFTER => {
                self.air.after(game, regs);
                events[1].execute(game, AIR_LOSS_BEFORE)?;
            }
            WING_REMOVAL_BEFORE => {
                self.losses.before_air(game, regs);
                events[2].execute(game, WING_REMOVAL_AFTER)?;
            }
            WING_REMOVAL_AFTER => {
                self.losses.after_air(game, regs);
                events[2].execute(game, WING_REMOVAL_BEFORE)?;
            }
            TRANSPORT_DAMAGE_BEFORE => {
                self.losses.before_transport(game, regs);
                events[1].execute(game, TRANSPORT_DAMAGE_AFTER)?;
            }
            TRANSPORT_DAMAGE_AFTER => {
                self.losses.after(game, regs);
                events[1].execute(game, TRANSPORT_DAMAGE_BEFORE)?;
            }
            BUILDING_DAMAGE_BEFORE => {
                if !matches!(
                    game.image.which(events[1].watch.address),
                    Some(AIR_LOSS_BEFORE | TRANSPORT_DAMAGE_BEFORE | LAND_HIT)
                ) {
                    return Err(io::Error::other(
                        "unexpected air loss during native building damage",
                    ));
                }
                self.damage.before(game, regs, context.state);
                self.map_events.bombardment(game, regs, context.state);
                events[1].execute(game, BUILDING_LEVEL_NOTIFICATION)?;
                events[2].execute(game, BUILDING_DAMAGE_AFTER)?;
            }
            BUILDING_DAMAGE_AFTER => {
                self.damage.after(game, regs);
                events[1].execute(
                    game,
                    if self.land_attack.is_some() {
                        LAND_HIT
                    } else if self.naval_attack.is_some() {
                        TRANSPORT_DAMAGE_BEFORE
                    } else {
                        AIR_LOSS_BEFORE
                    },
                )?;
                events[2].execute(game, BUILDING_DAMAGE_BEFORE)?;
            }
            NAVAL_STRIKE_ROSTER => {
                self.engagements.strike(game, context.state, regs);
                events[0].execute(game, NAVAL_STRIKE_FINALIZE)?;
                events[1].execute(game, TRANSPORT_DAMAGE_BEFORE)?;
                events[2].execute(game, NAVAL_AA_BEGIN)?;
            }
            NAVAL_STRIKE_FINALIZE => {
                events[0].execute(game, STRIKE_RESOLVED)?;
                events[2].execute(game, NAVAL_RESULT_SELECT)?;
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
                if self.stack.take() != Some(regs.rsp)
                    || regs.r12 != context.state as u64
                    || self.mission.is_some()
                    || self.inner.is_some()
                {
                    return Err(io::Error::other("unexpected native combat update return"));
                }
                if site == HOURLY_AIR_END {
                    if game.image.which(events[1].watch.address) != Some(AIR_LOSS_BEFORE) {
                        self.air.fail("native air loss observation did not finish");
                    }
                    self.map_events.air_observed = true;
                } else {
                    self.engagements.end(game, context.state);
                }
            }
            _ => return Err(io::Error::other("unexpected native combat update site")),
        }
        Ok(())
    }

    pub(super) fn publish(&mut self, context: &mut Context) {
        context.publish(Ok(Update::Engagements(std::mem::take(
            &mut self.engagements,
        ))));
        context.publish(Ok(Update::AirLosses(Box::new(std::mem::take(
            &mut self.air,
        )))));
        context.publish(Ok(Update::NavalResults(Box::new(std::mem::take(
            &mut self.naval,
        )))));
        self.land.finish(&context.game);
        context.publish(Ok(Update::LandResults(Box::new(std::mem::take(
            &mut self.land,
        )))));
        context.publish(Ok(Update::CombatLosses(Box::new(std::mem::take(
            &mut self.losses,
        )))));
        context.publish(Ok(Update::BuildingDamage(Box::new(std::mem::take(
            &mut self.damage,
        )))));
        self.map_events.finish(&context.game);
        context.publish(Ok(Update::MapEvents(std::mem::take(&mut self.map_events))));
    }
}
