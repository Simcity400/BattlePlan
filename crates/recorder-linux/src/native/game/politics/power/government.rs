use super::{Event, Output, Result};
#[cfg(target_arch = "x86_64")]
use crate::native::game::Game;
use engine_events::politics_sites::Owner;
use replay_data::rows::{GovernmentCause, PowerSite};

pub(in crate::native::game) struct Government {
    owner: Owner,
    hour: i32,
    site: PowerSite,
    cause: GovernmentCause,
    decision: Vec<u8>,
    parties: [Option<(u32, Vec<u8>)>; 2],
}

impl Output {
    pub(in crate::native::game) fn government(&mut self, result: Result<Option<Box<Government>>>) {
        let change = match result {
            Ok(Some(change)) => *change,
            Ok(None) => return,
            Err(reason) => {
                self.failure.get_or_insert(reason);
                return;
            }
        };
        let parties = change
            .parties
            .map(|party| party.map(|(id, token)| (id, self.literal(&token))));
        let mut event = Event::government(
            change.owner,
            change.site,
            change.cause,
            Default::default(),
            parties,
        );
        event.hour = change.hour;
        if !change.decision.is_empty() {
            event.identity.origin_kind = replay_data::rows::PowerOriginKind::Decision;
            event.identity.keys[2] = self.literal(&change.decision);
        }
        self.events.push(event);
    }
}

#[cfg(target_arch = "x86_64")]
impl Government {
    pub(in crate::native::game) fn setup(
        game: &Game,
        regs: &libc::user_regs_struct,
        hour: i32,
        site: engine_sites::Rva,
    ) -> Result<Option<Box<Self>>> {
        use engine_native_parts::cpolitical_status_layout::RULING_PARTY;
        use engine_sites::linux::power;
        const ZERO: u64 = 1 << 6;
        let (status, next, source) = match site {
            power::CLEAR_POLITICS => (regs.rdi, 0, PowerSite::ClearPolitics),
            power::SETUP_PARTY => (regs.rdi, regs.rax, PowerSite::SetupPolitics),
            power::LOAD_PARTY => (regs.rbx, regs.rdi, PowerSite::SetupPolitics),
            power::FALLBACK_PARTY if regs.eflags & ZERO == 0 => return Ok(None),
            power::FALLBACK_PARTY => (regs.r8, 0, PowerSite::FallbackRulingParty),
            _ => return Err("unexpected native ruling party setup"),
        };
        let current = game.pointer(status as usize, RULING_PARTY)?;
        let parties = if site == power::FALLBACK_PARTY {
            [0, current]
        } else {
            [current, next as usize]
        };
        if parties[0] == parties[1] {
            return Ok(None);
        }
        Self::change(
            game,
            game.power_owner(status as usize)?,
            hour,
            source,
            GovernmentCause::ResetSetup,
            parties,
        )
        .map(Some)
    }

    pub(in crate::native::game) fn read(
        game: &Game,
        regs: &libc::user_regs_struct,
        hour: i32,
        command_stack: Option<u64>,
        decision: Option<&[u8]>,
    ) -> Result<Option<Box<Self>>> {
        use engine_native::cpolitical_party_layout as party;
        use engine_native_parts::cpolitical_status_layout as status;

        let status = regs.rdi as usize;
        let owner = game.power_owner(status)?;
        let ruling = game.pointer(status, status::RULING_PARTY)?;
        let previous = regs.rsi as usize;
        let mut old = None;
        let mut found = false;
        for pointer in game.pointers(status, status::PARTIES)? {
            found |= pointer == ruling;
            if previous != 0
                && game.pointer(pointer, party::IDEOLOGY_GROUP)? == previous
                && old.replace(pointer).is_some()
            {
                return Err("ambiguous native former ruling party");
            }
        }
        if !found || (previous != 0 && old.is_none()) {
            return Err("native ruling party changed outside the country's party list");
        }
        if old == Some(ruling) {
            return Ok(None);
        }
        let (site, cause) = Self::source(game, regs)?;
        let cause = Self::enclosing(game, regs, command_stack, cause);
        let mut change = Self::change(game, owner, hour, site, cause, [old.unwrap_or(0), ruling])?;
        change.decision = decision.unwrap_or_default().to_vec();
        Ok(Some(change))
    }

    fn change(
        game: &Game,
        owner: Owner,
        hour: i32,
        site: PowerSite,
        cause: GovernmentCause,
        [previous, next]: [usize; 2],
    ) -> Result<Box<Self>> {
        use crate::native::game::politics::{IDEOLOGY_GROUP, PARTY};
        use engine_native::cpolitical_party_layout as party;
        use engine_native_parts::cideology_group;

        let identify = |pointer| {
            if pointer == 0 {
                return Ok(None);
            }
            let (id, group) =
                party::identity_at(game, pointer, game.site(PARTY)?, game.site(IDEOLOGY_GROUP)?)?;
            let token = group
                .checked_add(cideology_group::TOKEN)
                .ok_or("invalid native ideology token")?;
            Ok::<_, &'static str>(Some((id, game.text(token)?)))
        };
        Ok(Box::new(Self {
            owner,
            hour,
            site,
            cause,
            decision: Vec::new(),
            parties: [identify(previous)?, identify(next)?],
        }))
    }

    fn source(game: &Game, regs: &libc::user_regs_struct) -> Result<(PowerSite, GovernmentCause)> {
        use GovernmentCause as Cause;
        use engine_sites::linux::{
            FORCE_GOVERNMENT_RETURN, GOVERNMENT_CIVIL_WAR_FIRST, GOVERNMENT_CIVIL_WAR_PARTY,
            GOVERNMENT_CIVIL_WAR_SECOND, GOVERNMENT_CONSOLE_PARTY, GOVERNMENT_CONSOLE_SUBJECT,
            GOVERNMENT_EFFECT, GOVERNMENT_PEACE, GOVERNMENT_SUBJECT, SET_POLITICS_RETURN,
        };

        let caller = game.image.which(game.pointer(regs.rsp as usize, 0)?);
        let outer = || {
            game.pointer(regs.rbp as usize, size_of::<usize>())
                .map(|pc| game.image.which(pc))
        };
        let cause = match caller {
            Some(FORCE_GOVERNMENT_RETURN) => {
                let cause = match outer()? {
                    Some(GOVERNMENT_SUBJECT) => Cause::SubjectGovernment,
                    Some(GOVERNMENT_PEACE) => Cause::PeaceForceGovernment,
                    Some(GOVERNMENT_CONSOLE_SUBJECT) => Cause::Console,
                    _ => Cause::NotIdentified,
                };
                return Ok((PowerSite::ForceRulingParty, cause));
            }
            Some(SET_POLITICS_RETURN) => match outer()? {
                Some(GOVERNMENT_EFFECT) => Cause::SetPoliticsEffect,
                Some(GOVERNMENT_CIVIL_WAR_FIRST | GOVERNMENT_CIVIL_WAR_SECOND) => Cause::CivilWar,
                _ => Cause::NotIdentified,
            },
            Some(GOVERNMENT_CIVIL_WAR_PARTY) => Cause::CivilWar,
            Some(GOVERNMENT_CONSOLE_PARTY) => Cause::Console,
            _ => return Ok((PowerSite::NotIdentified, Cause::NotIdentified)),
        };
        Ok((PowerSite::SetRulingParty, cause))
    }

    fn enclosing(
        game: &Game,
        regs: &libc::user_regs_struct,
        command_stack: Option<u64>,
        mut cause: GovernmentCause,
    ) -> GovernmentCause {
        use crate::native::game::Block;
        use collector_politics::events::government_cause;
        use engine_sites::linux::{
            ELECTION_ON_ACTION, GOVERNMENT_COUP, ON_ACTION_EFFECT, ON_ACTION_EVENT,
            ON_ACTION_RANDOM_EVENT,
        };

        let Some(limit) = command_stack else {
            return cause;
        };
        let mut frame = regs.rbp;
        let mut action = false;
        while frame >= regs.rsp && frame.saturating_add(16) <= limit {
            let Ok(record) = Block::<16>::read(game, frame as usize) else {
                break;
            };
            let (Ok(parent), Ok(pc)) = (record.pointer(0), record.pointer(8)) else {
                break;
            };
            let caller = game.image.which(pc);
            if action {
                if caller == Some(ELECTION_ON_ACTION) {
                    cause = government_cause(GovernmentCause::ElectionOnAction, cause);
                }
                break;
            }
            match caller {
                Some(GOVERNMENT_COUP) => {
                    cause = government_cause(GovernmentCause::CoupCompletion, cause)
                }
                Some(ON_ACTION_EFFECT | ON_ACTION_EVENT | ON_ACTION_RANDOM_EVENT) => action = true,
                _ => {}
            }
            if parent as u64 <= frame {
                break;
            }
            frame = parent as u64;
        }
        cause
    }
}
