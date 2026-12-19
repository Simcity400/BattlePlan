use super::{Cause, Charge, Game, Registers, Result, Rva, Site, Writers, site};
use crate::native::game::{
    politics::leaders::{ABILITY, TRAIT_TYPE},
    progress::{FOCUS, focus_token},
};
use collector_politics::events::Identity;
use engine_land_inputs::{active_ability_record as ability, cability};
use engine_native::cunit_leader;
use engine_native_parts::cunit_leader_trait;
use engine_sites::linux::{
    DAILY_PP_RESULT, FOCUS_REFUNDED, FOCUS_SPENT, PROMOTION_SPENT, RECRUITMENT_SPENT, war,
};
use replay_data::rows::{PowerAction as Action, PowerObjectKind, PowerOriginKind};

const COMMAND_LEADER: usize = 0x24;
const COMMAND_TRAIT: usize = 0x30;
const LEADER_ALLOCATOR: usize = 0xf78;
const SAVED_R15: usize = 0x08;
const SAVED_R13: usize = 0x18;
const SAVED_R12: usize = 0x20;
const IDEA: usize = 0x28;
const REPLACEMENT: usize = 0x30;
const ACTION_TYPE: usize = 8;
const ACTION_TARGET: usize = 0x1c;
const SCRIPTED_ACTION: Rva = Rva(0x4375510);
const ACTION_TEMPLATE: usize = 0x70;
const ACTION_KEY: usize = 0x10;
const SELECTOR_COUNTRY: usize = 8;
const SELECTOR_STATE: usize = 0xc;

pub(super) struct Scope {
    frame: u64,
    exit: Rva,
    identity: Identity,
    item: Vec<u8>,
}

pub(super) fn cause(caller: Option<Rva>) -> Cause {
    match caller {
        Some(DAILY_PP_RESULT) => Cause::DailyGain,
        Some(site::TIMED_ACTIVITY) => Cause::TimedActivity,
        Some(site::PP_EFFECT | site::CP_EFFECT) => Cause::ScriptEffect,
        Some(site::SCALED_EFFECT) => Cause::ScaledScriptEffect,
        Some(FOCUS_SPENT) => Cause::Focus,
        Some(FOCUS_REFUNDED) => Cause::FocusRefund,
        Some(site::ADVISOR_REMOVED) => Cause::AdvisorRemoval,
        Some(
            site::ADVISOR_ALLOCATED
            | site::ADVISOR_ROLE
            | site::HIRE_PP
            | site::HIRE_CP
            | site::REPLACE_PP
            | site::REPLACE_CP,
        ) => Cause::Advisor,
        Some(site::ATTACH_SCIENTIST) => Cause::ScientistFaction,
        Some(site::PROMOTE_AUTONOMY | site::REDUCE_AUTONOMY) => Cause::Autonomy,
        Some(site::DIPLOMACY | site::DIPLOMACY_NO_DEFICIT | site::SCRIPTED_DIPLOMACY) => {
            Cause::Diplomacy
        }
        Some(site::JUSTIFY_WAR) => Cause::WarJustification,
        Some(site::CALL_ALLY | site::JOIN_ALLY) => Cause::JoinWar,
        Some(site::ABILITY_ALLOCATION) => Cause::AbilityActivation,
        Some(site::DECISION) => Cause::Decision,
        Some(site::TIMEOUT) => Cause::DecisionTimeout,
        Some(site::TARGETED) => Cause::TargetedDecision,
        Some(site::IDEA) => Cause::Idea,
        Some(site::MIO_POLICY) => Cause::MioPolicy,
        Some(site::RAID_ALLOCATION | site::RAID_SPEND) => Cause::Raid,
        Some(site::REASSIGN_LEADER | site::ASSIGN_LEADER | site::ARMY_LEADER) => {
            Cause::LeaderAssignment
        }
        Some(site::MEDAL) => Cause::Medal,
        Some(site::AIR_ALLOCATION | site::AIR_SPEND) => Cause::AirAction,
        Some(site::CONSOLE_CP | site::CONSOLE_PP) => Cause::Console,
        Some(RECRUITMENT_SPENT) => Cause::LeaderRecruitment,
        Some(site::TACTIC) => Cause::PreferredTactic,
        Some(site::SCORCH) => Cause::ScorchedEarth,
        Some(site::OFFICER) => Cause::OfficerUpgrade,
        Some(site::CAPTAIN) => Cause::CaptainUpgrade,
        Some(site::PRIDE) => Cause::PrideOfFleet,
        Some(site::SPYMASTER) => Cause::SpyMaster,
        Some(site::TRAIT) => Cause::LeaderTrait,
        Some(PROMOTION_SPENT) => Cause::LeaderPromotion,
        Some(site::RECRUIT_SCIENTIST) => Cause::ScientistRecruitment,
        _ => Cause::NotIdentified,
    }
}

pub(super) fn focus(game: &Game, definition: usize) -> Result<Vec<u8>> {
    focus_token(game, definition, FOCUS, |key| game.site(key))?
        .ok_or("native focus charge without a focus")
}

fn local(game: &Game, frame: u64, offset: usize) -> Result<usize> {
    let address = (frame as usize)
        .checked_sub(offset)
        .ok_or("invalid native power writer local")?;
    game.pointer(address, 0)
}

impl Writers {
    pub(in crate::native::game) fn scope(
        &mut self,
        game: &Game,
        regs: &Registers,
        site: Rva,
    ) -> Result<()> {
        let exit = match site {
            war::DECISION => war::DECISION_END,
            war::TARGETED_DECISION => war::TARGETED_DECISION_END,
            war::TIMEOUT_FRAME => war::TIMEOUT_END,
            war::DIPLOMACY => war::DIPLOMACY_END,
            war::SCRIPTED_DIPLOMACY => war::SCRIPTED_DIPLOMACY_END,
            war::DECISION_END
            | war::TARGETED_DECISION_END
            | war::TIMEOUT_END
            | war::DIPLOMACY_END
            | war::SCRIPTED_DIPLOMACY_END => {
                return self
                    .scopes
                    .pop_if(|scope| scope.exit == site && scope.frame == regs.rbp + 8)
                    .map(|_| ())
                    .ok_or("unpaired native power source");
            }
            _ => return Ok(()),
        };
        let mut identity = Identity {
            action: Action::Execute,
            ..Default::default()
        };
        let item = if matches!(site, war::DIPLOMACY | war::SCRIPTED_DIPLOMACY) {
            let action = regs.rdi as usize;
            identity.set(0, Some(game.field(action, ACTION_TYPE)?));
            let target = game.field(action, ACTION_TARGET)?;
            identity.set(2, (target != 0).then_some(target));
            if game.pointer(action, 0)? == game.site(SCRIPTED_ACTION)? {
                let template = game.pointer(action, ACTION_TEMPLATE)?;
                game.text(template + ACTION_KEY)?
            } else {
                Vec::new()
            }
        } else {
            let (definition, selector) = match site {
                war::TARGETED_DECISION => (regs.rdx, Some(regs.rsi)),
                war::TIMEOUT_FRAME => {
                    identity.action = Action::Timeout;
                    (regs.rdi, Some(regs.rdx))
                }
                _ => (regs.rdi, None),
            };
            identity.origin_kind = PowerOriginKind::Decision;
            if let Some(selector) = selector {
                let country = game.field::<i32>(selector as usize, SELECTOR_COUNTRY)?;
                if country > 0 {
                    identity.set(2, Some(country as u32));
                } else {
                    let state = game.field(selector as usize, SELECTOR_STATE)?;
                    identity.set(3, (state != 0).then_some(state));
                }
            }
            game.decision_token(definition as usize)?
        };
        let frame = if site == war::TIMEOUT_FRAME {
            regs.rbp + 8
        } else {
            regs.rsp
        };
        self.scopes.push(Scope {
            frame,
            exit,
            identity,
            item,
        });
        Ok(())
    }

    pub(in crate::native::game) fn decision(&self) -> Option<&[u8]> {
        self.scopes
            .iter()
            .rev()
            .find(|scope| scope.identity.origin_kind == PowerOriginKind::Decision)
            .map(|scope| scope.item.as_slice())
    }

    pub(super) fn identify(
        &mut self,
        game: &Game,
        regs: &Registers,
        caller: Option<Rva>,
        charge: &mut Charge,
    ) -> Result<()> {
        let identity = &mut charge.event.identity;
        match caller {
            Some(FOCUS_SPENT | FOCUS_REFUNDED) => {
                identity.origin_kind = PowerOriginKind::Focus;
                if caller == Some(FOCUS_SPENT) {
                    identity.action = Action::Start;
                    let definition = game.pointer(
                        regs.r14 as usize,
                        engine_focus::cnational_focus_progress::CURRENT,
                    )?;
                    charge.item = focus(game, definition)?;
                } else {
                    identity.action = Action::Stop;
                    charge.item = self
                        .refunds
                        .remove(&regs.rbp)
                        .ok_or("native focus refund missing its focus")?;
                }
            }
            Some(site::IDEA) => {
                let outer = game.image.which(game.pointer(regs.rbp as usize, 8)?);
                let (saved, offset, action) = match outer {
                    Some(site::ADD_IDEA) => (SAVED_R12, IDEA, Action::Add),
                    Some(site::REMOVE_IDEA) => (SAVED_R13, IDEA, Action::Remove),
                    Some(site::REPLACE_IDEA) => (SAVED_R15, REPLACEMENT, Action::Replace),
                    _ => return Ok(()),
                };
                let command = local(game, regs.rbp, saved)?;
                charge.item = game.idea(game.pointer(command, offset)?)?;
                identity.action = action;
            }
            Some(site::HIRE_PP | site::HIRE_CP | site::REPLACE_PP | site::REPLACE_CP) => {
                let role = if matches!(caller, Some(site::HIRE_PP | site::HIRE_CP)) {
                    identity.action = Action::Add;
                    regs.r14
                } else {
                    identity.action = Action::Replace;
                    regs.rbx
                };
                let (character, token) = game.advisor_identity(role as usize)?;
                identity.set(1, Some(character));
                charge.slot = token;
            }
            Some(PROMOTION_SPENT) => {
                identity.action = Action::Promote;
                identity.object_kind = PowerObjectKind::Leader;
                identity.set_reference(Some(game.commander_handle(regs.r14 as usize)?));
            }
            Some(site::TRAIT) => {
                let handle = game.field::<u64>(regs.rbx as usize, COMMAND_LEADER)?;
                let traits = game.pointer(regs.rbx as usize, COMMAND_TRAIT)?;
                game.check(
                    traits,
                    TRAIT_TYPE,
                    "native trait charge definition mismatch",
                )?;
                if handle as u32 != cunit_leader::REFERENCE_TYPE {
                    return Err("native trait charge leader mismatch");
                }
                identity.set(0, Some(game.field(traits, cunit_leader_trait::TOKEN_ID)?));
                identity.action = Action::LearnTrait;
                identity.object_kind = PowerObjectKind::Leader;
                identity.set_reference(Some(handle));
            }
            Some(site::REASSIGN_LEADER | site::ASSIGN_LEADER) => {
                let leader = (regs.r15 as usize)
                    .checked_sub(LEADER_ALLOCATOR)
                    .ok_or("invalid native leader allocator")?;
                identity.object_kind = PowerObjectKind::Leader;
                identity.set_reference(Some(game.commander_handle(leader)?));
            }
            _ if matches!(
                charge.event.cause,
                Cause::Decision
                    | Cause::TargetedDecision
                    | Cause::DecisionTimeout
                    | Cause::Diplomacy
                    | Cause::ScriptEffect
                    | Cause::ScaledScriptEffect
                    | Cause::JoinWar
                    | Cause::WarJustification
                    | Cause::Blockade
            ) =>
            {
                if let Some(scope) = self.scopes.last() {
                    *identity = scope.identity;
                    charge.item.clone_from(&scope.item);
                    if identity.origin_kind != PowerOriginKind::Decision
                        && let Some(decision) = self.decision()
                    {
                        identity.origin_kind = PowerOriginKind::Decision;
                        charge.origin = decision.to_vec();
                    }
                }
            }
            _ => {}
        }
        let definition = match charge.event.site {
            Site::AbilityUpkeep => {
                identity.action = Action::Upkeep;
                let caster = game.pointer(regs.r15 as usize, ability::CASTER)?;
                if caster != 0 {
                    identity.object_kind = PowerObjectKind::Leader;
                    identity.set_reference(Some(game.commander_handle(caster)?));
                }
                game.pointer(regs.r15 as usize, ability::DEFINITION)?
            }
            Site::ActivateAbility => {
                identity.action = Action::Activate;
                regs.r13 as usize
            }
            Site::AllocateCommandPower if caller == Some(site::ABILITY_ALLOCATION) => {
                identity.action = Action::Activate;
                local(game, regs.rbp, SAVED_R13)?
            }
            _ => return Ok(()),
        };
        game.check(
            definition,
            ABILITY,
            "native ability charge definition mismatch",
        )?;
        charge.item = game.text(definition + cability::TOKEN)?;
        Ok(())
    }
}
