use super::{Choice, Game, Result, Rva, Source, World, war};
use crate::native::game::STATE;
use engine_native::cstate;
use engine_sites::linux::territory as site;
use replay_data::event_feed_rows::{EventFeedCause as Cause, EventFeedRoute as Route};

const STATE_ID: usize = 0x48;

fn route(caller: Rva) -> Result<Route> {
    Ok(match caller {
        site::RELEASE_EFFECT => Route::ReleaseEffect,
        site::RELEASE_ON_CONTROLLED => Route::ReleaseOnControlledEffect,
        site::RELEASE_PUPPET => Route::ReleasePuppetEffect,
        site::RELEASE_PUPPET_ON_CONTROLLED => Route::ReleasePuppetOnControlledEffect,
        site::RELEASE_AUTONOMY => Route::ReleaseAutonomyEffect,
        site::RELEASE_COMMAND_CALLER => Route::ReleaseCommand,
        site::TRANSFER_STATE => Route::TransferStateEffect,
        site::SET_STATE_OWNER => Route::SetStateOwnerEffect,
        site::TRANSFER_STATE_TO => Route::TransferStateToEffect,
        site::SET_STATE_OWNER_TO => Route::SetStateOwnerToEffect,
        site::STATE_RELEASE => Route::StateRelease,
        site::STATE_ANNEX => Route::StateAnnex,
        site::STATE_READ => Route::StateRead,
        site::STATE_IMPASSABLE => Route::StateImpassable,
        site::STATE_DAILY => Route::StateDaily,
        site::BORDER_ATTACKER_WINS => Route::StateBorderWar,
        site::BORDER_DEFENDER_WINS => Route::StateBorderWarSecond,
        site::CIVIL_WAR_TRANSFER => Route::StateCivilWarTransfer,
        site::CIVIL_WAR => Route::StateCivilWar,
        site::CIVIL_WAR_SECOND => Route::StateCivilWarSecond,
        site::CONSOLE_OWNER => Route::ConsoleStateOwner,
        site::OWNER_FIX => Route::StateOwnerFix,
        site::STATE_HISTORY => Route::StateHistory,
        site::PEACE_BENEFICIARY => Route::StatePeaceBeneficiary,
        site::PEACE_WINNER => Route::StatePeaceWinner,
        site::PEACE_LIBERATED_FIRST | site::PEACE_LIBERATED_REST => Route::StatePeaceLiberated,
        _ => return Err("unclassified native territory event caller"),
    })
}

fn owner(game: &Game, state: usize) -> Result<(u32, u32)> {
    game.check(state, STATE, "native ownership event state type mismatch")?;
    Ok((
        game.field(state, STATE_ID)?,
        game.field(state, cstate::OWNER)?,
    ))
}

fn performed(
    game: &Game,
    regs: &libc::user_regs_struct,
    entry: Rva,
    enclosing: Cause,
) -> Result<Cause> {
    let caller = game
        .image
        .which(game.pointer(regs.rsp as usize, 0)?)
        .ok_or("unknown native territory event caller")?;
    let third = regs.rdx as u8 != 0;
    let fourth = entry != site::RELEASE_COMMAND && regs.rcx as u8 != 0;
    Ok(Cause {
        route: route(caller)?,
        within: enclosing.route,
        conference: enclosing.conference,
        flags: u8::from(third) | (u8::from(fourth) << 1),
        ..Cause::default()
    })
}

struct Transfer {
    return_slot: usize,
    state: usize,
    owner: u32,
    cause: Cause,
}

#[derive(Default)]
pub(super) struct Observer {
    transfers: Vec<Transfer>,
}

impl Observer {
    pub(super) fn settled(&self) -> bool {
        self.transfers.is_empty()
    }

    pub(super) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &libc::user_regs_struct,
        at: Rva,
        war: &mut war::Observer,
    ) -> Result<Vec<Choice>> {
        let event = match at {
            site::OWNER_SET => {
                let before = self
                    .transfers
                    .pop()
                    .filter(|before| before.return_slot == regs.rbp as usize + 8)
                    .ok_or("unpaired native ownership event")?;
                let (id, current) = owner(game, before.state)?;
                if before.cause.state != Some(id) {
                    return Err("native state identity changed during SetOwner");
                }
                if before.owner == current {
                    return Ok(Vec::new());
                }
                let world = World::read(game, state)?;
                world.war_event(
                    state,
                    Source::StateTransfer,
                    world.country(current)?.0,
                    world.country(before.owner)?.0,
                    before.cause,
                )?
            }
            site::RELEASE_END | site::RELEASE_COMMAND_END => {
                war.leave(regs.rbp as usize + 8, at)?;
                return Ok(Vec::new());
            }
            site::SET_OWNER | site::RELEASE | site::RELEASE_COMMAND => {
                let cause = performed(game, regs, at, war.inside())?;
                let object = regs.rdi as usize;
                if at == site::SET_OWNER {
                    let (id, owner) = owner(game, object)?;
                    self.transfers.push(Transfer {
                        return_slot: regs.rsp as usize,
                        state: object,
                        owner,
                        cause: Cause {
                            state: Some(id),
                            ..cause
                        },
                    });
                    return Ok(Vec::new());
                }
                let exit = if at == site::RELEASE {
                    site::RELEASE_END
                } else {
                    site::RELEASE_COMMAND_END
                };
                war.enter(regs.rsp as usize, exit, cause);
                let world = World::read(game, state)?;
                let actor = world.country_object(object)?;
                let target = world.country(game.field(regs.rsi as usize, 0)?)?.0;
                world.war_event(state, Source::Release, actor, target, cause)?
            }
            _ => return Err("unexpected native territory event site"),
        };
        Ok(vec![Choice::plain(event)])
    }
}
