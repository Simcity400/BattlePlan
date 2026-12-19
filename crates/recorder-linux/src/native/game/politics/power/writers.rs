mod identity;

use super::{Charge, Event, Result};
use crate::native::game::{COUNTRY, COUNTRY_POLITICS, CURRENT_GAME, Game, POLITICAL_STATUS};
use collector_politics::events::delta_operation;
use engine_events::politics_sites::{Owner, command_owner_at, status_owner_at};
use engine_native::{ccountry::COMMAND_POWER, cgame_state};
use engine_native_parts::cpolitical_status_layout::POLITICAL_POWER;
use engine_sites::{
    Rva,
    linux::{DAILY_CP_ADD, DAILY_CP_RESULT, power as site},
};
use libc::user_regs_struct as Registers;
use replay_data::rows::{
    PowerAction, PowerCause as Cause, PowerCurrency as Currency, PowerOperation as Operation,
    PowerSite as Site,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(in crate::native::game) struct Writers {
    pending: HashMap<u64, Pending>,
    refunds: HashMap<u64, Vec<u8>>,
    blockades: HashSet<u64>,
    crews: HashMap<u64, Crew>,
    scopes: Vec<identity::Scope>,
}

struct Crew {
    country: u64,
    region: Option<u32>,
    action: PowerAction,
}

struct Pending {
    account: usize,
    result: Rva,
    charge: Box<Charge>,
}

impl Game {
    pub(super) fn power_owner(&self, status: usize) -> Result<Owner> {
        status_owner_at(
            self,
            status,
            COUNTRY_POLITICS,
            self.site(COUNTRY)?,
            self.site(POLITICAL_STATUS)?,
        )
    }
}

impl Charge {
    fn read(
        game: &Game,
        account: usize,
        hour: i32,
        site: Site,
        currency: Currency,
        cause: Cause,
    ) -> Result<Box<Self>> {
        let (owner, field) = match currency {
            Currency::Political => (game.power_owner(account)?, POLITICAL_POWER),
            Currency::Command => (
                command_owner_at(game, account, game.site(COUNTRY)?)?,
                COMMAND_POWER,
            ),
        };
        Ok(Box::new(Self {
            event: Event {
                country: owner.country,
                instance: owner.instance,
                hour,
                site,
                currency,
                cause,
                before: game.field(account, field)?,
                ..Default::default()
            },
            ..Default::default()
        }))
    }

    fn request(&mut self, amount: i64) {
        self.event.requested = Some(amount);
        self.event.operation = delta_operation(self.event.cause, self.event.requested);
    }
}

impl Writers {
    pub(in crate::native::game) fn settled(&mut self) -> bool {
        if self.pending.is_empty()
            && self.refunds.is_empty()
            && self.blockades.is_empty()
            && self.crews.is_empty()
            && self.scopes.is_empty()
        {
            return true;
        }
        *self = Self::default();
        false
    }

    pub(in crate::native::game) fn hit(
        &mut self,
        game: &Game,
        regs: &Registers,
        hour: i32,
        site: Rva,
    ) -> Result<Option<Box<Charge>>> {
        match site {
            site::BLOCKADE_TAIL => {
                if !self.blockades.insert(regs.rsp) {
                    return Err("duplicate native blockade charge");
                }
            }
            site::FOCUS_TO_REFUND => {
                let token = identity::focus(game, regs.rbx as usize)?;
                if self.refunds.insert(regs.rbp, token).is_some() {
                    return Err("duplicate native focus refund");
                }
            }
            site::GROUND_CREW_BEGIN => {
                let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
                let regions = game.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
                let crew = Crew {
                    country: regs.rdi,
                    region: game.mission_region(regs.rsi as usize, regions)?,
                    action: if regs.rcx as i64 > 0 {
                        PowerAction::Start
                    } else {
                        PowerAction::Stop
                    },
                };
                if self.crews.insert(regs.rsp, crew).is_some() {
                    return Err("duplicate native ground crew assignment");
                }
            }
            site::GROUND_CREW_END => {
                if self.crews.remove(&(regs.rbp + 8)).is_none() {
                    return Err("native ground crew result without an assignment");
                }
            }
            site::ADD_PP | site::ADD_CP => {
                let caller = game.image.which(game.pointer(regs.rsp as usize, 0)?);
                let (writer, currency, result, amount) = if site == site::ADD_PP {
                    (
                        Site::AddPoliticalPower,
                        Currency::Political,
                        site::PP_SIGNAL,
                        regs.rsi as i64,
                    )
                } else {
                    (
                        Site::AddCommandPower,
                        Currency::Command,
                        site::CP_ADDED,
                        game.field(regs.rsi as usize, 0)?,
                    )
                };
                let cause = if self.blockades.remove(&regs.rsp) {
                    Cause::Blockade
                } else {
                    identity::cause(caller)
                };
                let mut charge =
                    Charge::read(game, regs.rdi as usize, hour, writer, currency, cause)?;
                charge.request(amount);
                self.identify(game, regs, caller, &mut charge)?;
                self.begin(regs.rsp, regs.rdi, result, charge)?;
            }
            site::SET_PP => {
                let mut charge = Charge::read(
                    game,
                    regs.r15 as usize,
                    hour,
                    Site::SetPoliticalPower,
                    Currency::Political,
                    Cause::ScriptEffect,
                )?;
                charge.event.requested = Some((regs.rax as i64).wrapping_sub(charge.event.before));
                charge.event.operation = Operation::Set;
                self.identify(game, regs, None, &mut charge)?;
                self.begin(regs.rbp, regs.r15, site::SET_PP_SIGNAL, charge)?;
            }
            DAILY_CP_ADD | site::REFUND_CP => {
                let (account, cause, result, amount) = if site == DAILY_CP_ADD {
                    (regs.r15, Cause::DailyGain, DAILY_CP_RESULT, regs.rdx)
                } else {
                    (
                        regs.r14,
                        Cause::AllocationRefund,
                        site::REFUND_COMPLETE,
                        regs.rax,
                    )
                };
                let mut charge = Charge::read(
                    game,
                    account as usize,
                    hour,
                    Site::AddCommandPower,
                    Currency::Command,
                    cause,
                )?;
                charge.request(amount as i64);
                if site == site::REFUND_CP
                    && game.image.which(game.pointer(regs.rbp as usize, 8)?)
                        == Some(site::GROUND_CREW_RELEASE)
                {
                    let frame = game.pointer(regs.rbp as usize, 0)?;
                    self.crew(frame as u64, account, &mut charge)?;
                }
                self.begin(regs.rbp, account, result, charge)?;
            }
            site::ALLOCATE_CP => {
                let caller = game.image.which(game.pointer(regs.rbp as usize, 8)?);
                let mut charge = Charge::read(
                    game,
                    regs.r13 as usize,
                    hour,
                    Site::AllocateCommandPower,
                    Currency::Command,
                    identity::cause(caller),
                )?;
                charge.request((regs.r14 as i64).wrapping_neg());
                self.identify(game, regs, caller, &mut charge)?;
                self.begin(regs.rbp, regs.r13, site::ALLOCATION_COMPLETE, charge)?;
            }
            site::ALLOCATION_CLAMP if self.pending.contains_key(&regs.rbp) => {}
            site::REFUND_COMPLETE | site::ALLOCATION_COMPLETE
                if !self.pending.contains_key(&regs.rbp) => {}
            site::PP_SIGNAL
            | site::CP_ADDED
            | site::SET_PP_SIGNAL
            | DAILY_CP_RESULT
            | site::ALLOCATION_COMPLETE
            | site::REFUND_COMPLETE => {
                return self.finish(game, regs, hour, site).map(Some);
            }
            site::PP_NO_DEFICIT_STORE => {
                let caller = game.image.which(game.pointer(regs.rbp as usize, 8)?);
                let mut charge = Charge::read(
                    game,
                    regs.r14 as usize,
                    hour,
                    Site::AddPoliticalPowerNoDeficit,
                    Currency::Political,
                    identity::cause(caller),
                )?;
                charge.request((regs.rbx as i64).wrapping_sub(charge.event.before));
                charge.event.after = regs.rax as i64;
                self.identify(game, regs, caller, &mut charge)?;
                return Ok(Some(charge));
            }
            site::CLEAR_POLITICS => {
                let mut charge = Charge::read(
                    game,
                    regs.rdi as usize,
                    hour,
                    Site::ClearPolitics,
                    Currency::Political,
                    Cause::ResetSetup,
                )?;
                charge.event.operation = Operation::Reset;
                charge.event.requested = Some(charge.event.before.wrapping_neg());
                charge.event.after = 0;
                return Ok(Some(charge));
            }
            _ => return self.command_store(game, regs, hour, site).map(Some),
        }
        Ok(None)
    }

    fn crew(&self, frame: u64, country: u64, charge: &mut Charge) -> Result<()> {
        let crew = self
            .crews
            .get(&(frame + 8))
            .filter(|crew| crew.country == country)
            .ok_or("native ground crew assignment changed owner")?;
        charge.event.identity.action = crew.action;
        charge.event.identity.set(4, crew.region);
        Ok(())
    }

    fn begin(&mut self, frame: u64, account: u64, result: Rva, charge: Box<Charge>) -> Result<()> {
        let pending = Pending {
            account: account as usize,
            result,
            charge,
        };
        if self.pending.insert(frame, pending).is_some() {
            return Err("duplicate native power writer frame");
        }
        Ok(())
    }

    fn finish(
        &mut self,
        game: &Game,
        regs: &Registers,
        hour: i32,
        site: Rva,
    ) -> Result<Box<Charge>> {
        let frame = if matches!(site, site::PP_SIGNAL | site::CP_ADDED) {
            regs.rbp
                .checked_add(8)
                .ok_or("invalid native power writer frame")?
        } else {
            regs.rbp
        };
        let account = match site {
            site::SET_PP_SIGNAL | DAILY_CP_RESULT => regs.r15,
            site::ALLOCATION_COMPLETE => regs.r13,
            _ => regs.r14,
        };
        let Pending {
            account,
            mut charge,
            ..
        } = self
            .pending
            .remove(&frame)
            .filter(|p| {
                p.account == account as usize && p.result == site && p.charge.event.hour == hour
            })
            .ok_or("native power writer result without a matching request")?;
        let field = match charge.event.currency {
            Currency::Political => POLITICAL_POWER,
            Currency::Command => COMMAND_POWER,
        };
        charge.event.after = game.field(account, field)?;
        Ok(charge)
    }

    fn command_store(
        &mut self,
        game: &Game,
        regs: &Registers,
        hour: i32,
        site: Rva,
    ) -> Result<Box<Charge>> {
        let caller = if site == site::SPEND_CP {
            game.image.which(game.pointer(regs.rbp as usize, 8)?)
        } else {
            None
        };
        let (account, writer, cause, stored) = match site {
            site::SPEND_CP => (
                regs.rdi,
                Site::SpendCommandPower,
                identity::cause(caller),
                regs.rdx,
            ),
            site::ALLOCATION_CLAMP => (
                regs.r13,
                Site::AllocateCommandPower,
                Cause::CapCorrection,
                regs.rdx,
            ),
            site::RELEASE_CLAMP => (
                regs.r14,
                Site::ReleaseCommandPower,
                Cause::CapCorrection,
                regs.rdx,
            ),
            site::RESET_CP => (regs.r14, Site::ResetCountry, Cause::ResetSetup, regs.rax),
            site::ACTIVATE_ABILITY => (
                regs.r14,
                Site::ActivateAbility,
                Cause::AbilityActivation,
                regs.rcx,
            ),
            site::ABILITY_UPKEEP => (
                regs.rax,
                Site::AbilityUpkeep,
                Cause::AbilityUpkeep,
                regs.rcx,
            ),
            site::GROUND_CREW => (regs.rcx, Site::GroundCrew, Cause::AirAction, regs.rax),
            _ => return Err("unexpected native command power writer"),
        };
        let mut charge = Charge::read(
            game,
            account as usize,
            hour,
            writer,
            Currency::Command,
            cause,
        )?;
        charge.event.after = stored as i64;
        match site {
            site::RESET_CP => charge.event.operation = Operation::Reset,
            site::ALLOCATION_CLAMP | site::RELEASE_CLAMP => {
                charge.event.operation = Operation::AllocationClamp
            }
            _ => charge.request(charge.event.after.wrapping_sub(charge.event.before)),
        }
        if site == site::GROUND_CREW {
            self.crew(regs.rbp, account, &mut charge)?;
        }
        self.identify(game, regs, caller, &mut charge)?;
        Ok(charge)
    }
}
