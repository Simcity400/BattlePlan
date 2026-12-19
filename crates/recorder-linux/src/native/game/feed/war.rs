mod link;

use super::{Choice, Event, Game, Identity, Recorded, Result, Rva, SCOPE, Source, World, scope};
use crate::native::game::CURRENT_DATE;
use engine_sites::linux::{effects, war as site};
use libc::user_regs_struct as Registers;
use replay_data::event_feed_rows::{EventFeedCause as Cause, EventFeedRoute as Route};

const MAIN_LOSER: usize = 0x2c;
const MAIN_WINNER: usize = 0x30;
const ANNEX_SCOPE: usize = 0x158;

struct Context {
    frame: usize,
    exit: Rva,
    cause: Cause,
}

#[derive(Default)]
pub(super) struct Observer {
    contexts: Vec<Context>,
    links: Vec<link::Pending>,
}

fn route(game: &Game, stack: usize) -> Result<Route> {
    let caller = game.pointer(stack, 0)?;
    Ok(match game.image.which(caller) {
        Some(site::DIPLOMATIC_COMMAND) => Route::DiplomaticCommand,
        Some(site::DECLARE_WAR_EFFECT) => Route::DeclareWarEffect,
        Some(site::CIVIL_WAR_DECLARATION) => Route::CivilWarDeclaration,
        Some(site::GIVE_GUARANTEE) => Route::GiveGuaranteeEffect,
        Some(site::GIVE_MILITARY_ACCESS) => Route::GiveMilitaryAccessEffect,
        Some(site::EMBARGO) => Route::EmbargoEffect,
        Some(site::GIVE_MARKET_ACCESS) => Route::GiveMarketAccessEffect,
        Some(site::OFFER_JOIN_FACTION) => Route::OfferJoinFaction,
        Some(site::CONSOLE_DIPLOMACY) => Route::ConsoleDiplomacy,
        Some(site::START_CIVIL_WAR) => Route::StartCivilWarEffect,
        Some(site::COUP) => Route::Coup,
        Some(site::CONSOLE_CIVIL_WAR) => Route::ConsoleCivilWar,
        Some(site::CONSOLE_CIVIL_WAR_SECOND) => Route::ConsoleCivilWarSecond,
        Some(site::DECLARATION_JOIN) => Route::DeclarationJoin,
        Some(site::ADD_TO_WAR) => Route::AddToWarEffect,
        Some(site::SUBJECT_JOINS_OVERLORD) => Route::SubjectJoinsOverlord,
        Some(site::OVERLORD_JOINS_SUBJECT) => Route::OverlordJoinsSubject,
        Some(site::JOIN_ALLY) => Route::JoinAlly,
        Some(site::CALL_ALLY) => Route::CallAlly,
        Some(site::CIVIL_WAR_TRANSFER_END) => Route::CivilWarTransferEnd,
        Some(site::ANNEX_END_WAR) => Route::AnnexEnd,
        Some(site::SUBJECT_OVERLORD_END) => Route::SubjectOverlordEnd,
        Some(site::SUBJECT_WARS_END) => Route::SubjectWarsEnd,
        Some(site::STATUS_RESET_END) => Route::StatusResetEnd,
        Some(site::PEACE_END) => Route::PeaceEnd,
        Some(site::CONSOLE_PEACE) => Route::ConsolePeace,
        Some(site::START_PEACE_CONFERENCE) => Route::StartPeaceConferenceEffect,
        Some(site::WHITE_PEACE) => Route::WhitePeaceEffect,
        Some(site::SURRENDER) => Route::Surrender,
        Some(site::PEACE_PROPOSAL) => Route::PeaceProposal,
        Some(site::CIVIL_WAR_ANNEX) => Route::CivilWarAnnex,
        Some(site::CONSOLE_ANNEX) => Route::ConsoleAnnex,
        Some(site::CONSOLE_ANNEX_SECOND) => Route::ConsoleAnnexSecond,
        Some(site::INTEGRATION) => Route::Integration,
        Some(site::BORDER_ATTACKER_ANNEX) => Route::BorderWarAnnex,
        Some(site::BORDER_DEFENDER_ANNEX) => Route::BorderWarAnnexSecond,
        Some(site::PEACE_ANNEX | site::PEACE_ANNEX_TAIL) => Route::PeaceAnnex,
        Some(site::ANNEX_EFFECT) => Route::AnnexEffect,
        Some(site::TRANSFER_STATE_TO_ANNEX) => Route::TransferStateToAnnex,
        Some(site::TRANSFER_STATE_ANNEX) => Route::TransferStateAnnex,
        _ => return Err("unclassified native war event caller"),
    })
}

impl Observer {
    pub(super) fn settled(&self) -> bool {
        self.contexts.is_empty() && self.links.is_empty()
    }

    pub(super) fn inside(&self) -> Cause {
        self.contexts
            .last()
            .map(|context| context.cause)
            .unwrap_or_default()
    }

    fn nested(&self, mut cause: Cause) -> Cause {
        let enclosing = self.inside();
        cause.within = enclosing.route;
        cause.conference = cause.conference.or(enclosing.conference);
        cause
    }

    pub(super) fn attribute(&self, site: Rva, choices: &mut [Choice]) {
        let cause = match site {
            effects::SELECT | effects::SELECT_TIMED => self.nested(Cause {
                route: Route::Decision,
                ..Cause::default()
            }),
            effects::TARGETED_TIMEOUT => self.nested(Cause {
                route: Route::DecisionTimeout,
                ..Cause::default()
            }),
            _ => self.inside(),
        };
        for choice in choices {
            choice.event.cause = Recorded::Value(cause);
        }
    }

    pub(super) fn enter(&mut self, frame: usize, exit: Rva, cause: Cause) {
        let cause = self.nested(cause);
        self.contexts.push(Context { frame, exit, cause });
    }

    pub(super) fn leave(&mut self, frame: usize, exit: Rva) -> Result<()> {
        self.contexts
            .pop()
            .filter(|context| context.frame == frame && context.exit == exit)
            .map(|_| ())
            .ok_or("unpaired native war event return")
    }

    fn context(&mut self, frame: usize, exit: Rva) -> Result<&mut Context> {
        self.contexts
            .last_mut()
            .filter(|context| context.frame == frame && context.exit == exit)
            .ok_or("native war event outside its creator")
    }

    fn begin(&mut self, game: &Game, state: usize, regs: &Registers, site: Rva) -> Result<()> {
        let stack = regs.rsp as usize;
        let (route, exit) = match site {
            site::ON_ACTION => (Route::OnAction, site::ON_ACTION_END),
            site::SCRIPTED_DIPLOMACY => (Route::ScriptedDiplomacy, site::SCRIPTED_DIPLOMACY_END),
            site::DECISION => (Route::Decision, site::DECISION_END),
            site::TARGETED_DECISION => (Route::TargetedDecision, site::TARGETED_DECISION_END),
            site::TIMEOUT_FRAME => (Route::DecisionTimeout, site::TIMEOUT_END),
            site::APPLY_CONFERENCE => (Route::PeaceApplication, site::APPLY_CONFERENCE_END),
            site::DIPLOMACY => (route(game, stack)?, site::DIPLOMACY_END),
            site::CIVIL_WAR => (route(game, stack)?, site::CIVIL_WAR_END),
            site::JOIN_WAR => (route(game, stack)?, site::JOIN_WAR_END),
            site::CREATE_CONFERENCE => (route(game, stack)?, site::CREATE_CONFERENCE_END),
            site::ANNEX => (route(game, stack)?, site::ANNEX_END),
            _ => return Err("unexpected native war event site"),
        };
        let mut cause = Cause {
            route,
            ..Cause::default()
        };
        match site {
            site::APPLY_CONFERENCE => {
                cause.conference = Some(game.conference_identity(regs.rdi as usize)?)
            }
            site::JOIN_WAR => {
                let ally = game.field(regs.rsi as usize, 0)?;
                cause.ally = Some(World::read(game, state)?.country(ally)?.0);
                cause.reason = Some(regs.rcx as u32);
                cause.flags = u8::from(regs.r8 as u8 != 0);
            }
            site::CREATE_CONFERENCE => cause.flags = u8::from(game.field::<u8>(stack, 8)? != 0),
            site::ANNEX => {
                cause.flags = u8::from(regs.rcx as u8 != 0) | (u8::from(regs.r8 as u8 != 0) << 1);
            }
            _ => {}
        }
        let frame = if site == site::TIMEOUT_FRAME {
            regs.rbp as usize + 8
        } else {
            stack
        };
        self.enter(frame, exit, cause);
        Ok(())
    }

    pub(super) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &Registers,
        site: Rva,
    ) -> Result<Vec<Choice>> {
        let frame = regs.rbp as usize + 8;
        match site {
            site::DIPLOMACY_END
            | site::ON_ACTION_END
            | site::SCRIPTED_DIPLOMACY_END
            | site::DECISION_END
            | site::TARGETED_DECISION_END
            | site::TIMEOUT_END
            | site::CIVIL_WAR_END
            | site::JOIN_WAR_END
            | site::CREATE_CONFERENCE_END
            | site::APPLY_CONFERENCE_END
            | site::ANNEX_END => {
                self.leave(frame, site)?;
                return Ok(Vec::new());
            }
            site::LINK_WAR => {
                self.links
                    .push(link::Pending::read(game, state, regs, self.inside())?);
                return Ok(Vec::new());
            }
            site::WAR_LINKED => {
                let pending = self
                    .links
                    .pop()
                    .ok_or("unpaired native war relation link")?;
                let event = pending.returned(game, state, regs, self.inside())?;
                return Ok(vec![Choice::plain(event)]);
            }
            site::ANNEX_ACTION | site::START_CONFERENCE | site::END_WAR => {}
            _ => {
                self.begin(game, state, regs, site)?;
                return Ok(Vec::new());
            }
        }
        let world = World::read(game, state)?;
        let object = regs.rdi as usize;
        let (source, actor, target, cause) = match site {
            site::ANNEX_ACTION => {
                let context = self.context(frame, site::ANNEX_END)?;
                let [actor, target] = world.annex(regs)?;
                (Source::Annex, actor, target, context.cause)
            }
            site::START_CONFERENCE => {
                let context = self.context(frame, site::CREATE_CONFERENCE_END)?;
                context.cause.conference = Some(game.conference_identity(object)?);
                let winner = world.country(game.field(object, MAIN_WINNER)?)?.0;
                let loser = world.country(game.field(object, MAIN_LOSER)?)?.0;
                (Source::PeaceConference, winner, loser, context.cause)
            }
            site::END_WAR => {
                let [first, second] = link::endpoints(game, object)?;
                let cause = self.nested(Cause {
                    route: route(game, regs.rsp as usize)?,
                    flags: u8::from(regs.rsi as u8 != 0),
                    ..Cause::default()
                });
                (
                    Source::WarEnded,
                    world.country(first)?.0,
                    world.country(second)?.0,
                    cause,
                )
            }
            _ => return Err("unexpected native war event site"),
        };
        let event = world.war_event(state, source, actor, target, cause)?;
        Ok(vec![Choice::plain(event)])
    }
}

impl World<'_> {
    fn annex(&self, regs: &Registers) -> Result<[Identity; 2]> {
        let root = regs.rdx as usize;
        if root.checked_add(ANNEX_SCOPE) != Some(regs.rbp as usize) || regs.rcx != 0 {
            return Err("native annex action frame mismatch");
        }
        let country = |scope| -> Result<Identity> {
            self.game
                .check(scope, SCOPE, "native annex scope type mismatch")?;
            Ok(self.country(self.game.field(scope, scope::COUNTRY_TAG)?)?.0)
        };
        Ok([
            country(root)?,
            country(self.game.pointer(root, scope::FROM)?)?,
        ])
    }

    pub(super) fn war_event(
        &self,
        state: usize,
        source: Source,
        actor: Identity,
        target: Identity,
        cause: Cause,
    ) -> Result<Event> {
        Ok(Event {
            sequence: 0,
            generation: 0,
            hour: self.game.field(state, CURRENT_DATE + 8)?,
            source,
            actor,
            target,
            cause: Recorded::Value(cause),
            script: None,
        })
    }
}
