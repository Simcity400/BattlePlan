use super::super::decisions::marker;
use super::{
    Change, Choice, Container, Decision, Game, Registers, Result, Rva, Source,
    TARGETED_STATUS_LOCAL, World, local, owner, status,
};
use crate::native::game::CURRENT_DATE;
use engine_sites::linux::lifecycle::*;
use replay_data::event_feed_rows::decisions::{
    DecisionChange, ITERATION, MOVED, Operation, REENABLE, SWAP, TAKEN, TARGETED, TARGETED_TIMED,
};

const TAKEN_TIMER_INDEX_LOCAL: usize = 0x3c;

pub(super) enum Write {
    Append(u32),
    Move(u32, u8),
    Update,
    Erase(u8),
}

impl Write {
    pub(super) fn apply(
        self,
        game: &Game,
        actor: u32,
        object: usize,
        definition: usize,
        kind: Container,
    ) -> Result<(u32, DecisionChange)> {
        let container = kind as u8 + 1;
        let mut labels = game.decision_ids();
        let mut change = DecisionChange::new(Operation::Store, container);
        let instance = match self {
            Self::Append(ordinal) => {
                change.ordinal = ordinal;
                labels.assign(None, actor, object, definition, container)?
            }
            Self::Move(ordinal, flags) => {
                if container != REENABLE {
                    return Err("native cooldown moved into a different container");
                }
                change.ordinal = ordinal;
                change.flags = MOVED | flags;
                labels.reenable(actor, object, definition)?
            }
            Self::Update | Self::Erase(_) => {
                let (retained, id) = labels.member(actor, object, definition)?;
                if retained != container && !(container == TARGETED && retained == TARGETED_TIMED) {
                    return Err("native decision changed containers outside its writer");
                }
                change.container = retained;
                if let Self::Erase(flags) = self {
                    labels.retire(actor, object, definition)?;
                    change.operation = Operation::Erase;
                    change.flags = flags;
                } else {
                    change.operation = Operation::Update;
                }
                id
            }
        };
        Ok((instance, change))
    }
}

impl Decision {
    pub(super) fn taken(
        &self,
        game: &Game,
        state: usize,
        operation: Operation,
        flags: u8,
        ordinal: u32,
    ) -> Result<Choice> {
        let mut choice = self.choice(game, state, Source::ScriptState)?;
        let mut change = DecisionChange::new(operation, TAKEN);
        change.ordinal = ordinal;
        change.flags = flags;
        let script = choice.event.script.as_mut().unwrap();
        script.instance = Some(if operation == Operation::Store {
            change.flags |= game.permanent(self.definition)?;
            script.lifecycle = Some(0);
            script.days = Some(0);
            game.decision_ids().fresh()?
        } else {
            0
        });
        script.change = Some(Change::Decision(change));
        Ok(choice)
    }

    fn tick(mut self, days: u64) -> Result<Self> {
        if self.days.map(|before| before.wrapping_sub(1)) != Some(days as i32) {
            return Err("native decision duration decrement differs");
        }
        self.days = Some(days as i32);
        Ok(self)
    }
}

fn removal_slot(game: &Game, status: u64, ordinal: u32) -> Result<u64> {
    let address = game
        .array(status as usize, status::REMOVE, 8)?
        .element(ordinal, 8)
        .ok_or("native decision removal index outside the registry")?;
    game.field(address, 0)
}

fn cooldown(game: &Game, status: u64) -> Result<(Decision, u32)> {
    let timers = game.array(status as usize, status::RE_ENABLE, 8)?;
    let ordinal = timers
        .count
        .checked_sub(1)
        .ok_or("empty native cooldown append")?;
    let address = timers
        .element(ordinal, 8)
        .ok_or("native cooldown append outside the registry")?;
    let decision = Decision::member(
        game,
        owner(game, status)?,
        game.field(address, 0)?,
        Container::ReEnable,
    )?;
    Ok((decision, ordinal))
}

pub(super) fn read(game: &Game, state: usize, r: &Registers, site: Rva) -> Result<Vec<Choice>> {
    use Container::{ReEnable, Remove, Targeted, TargetedTimed, Timed};
    let member =
        |status, instance, kind| Decision::member(game, owner(game, status)?, instance, kind);
    let (decision, write) = match site {
        RESET_DECISIONS | RESTORE_DECISIONS => {
            let country = owner(game, r.rdi)?;
            let actor = World::read(game, state)?.country_object(country)?;
            let hour = game.field(state, CURRENT_DATE + 8)?;
            let change = DecisionChange::new(Operation::Invalidate, 0);
            game.decision_ids().invalidate(actor.id);
            return Ok(vec![marker(hour, actor, change)]);
        }
        SET_MISSION_DAYS => {
            let reference = game.decision_ids().owner(r.rdi as usize)?;
            let country = World::read(game, state)?.country(reference)?.1;
            let mut decision = Decision::member(game, country, r.rdi, Timed)?;
            decision.days = Some(r.rsi as i32);
            (decision, Write::Update)
        }
        TAKEN_APPENDED => {
            let ordinal = (r.rbx as u32)
                .checked_sub(1)
                .ok_or("empty native taken decision append")?;
            let decision = Decision::plain(game, r.r15, r.r14)?;
            return Ok(vec![decision.taken(
                game,
                state,
                Operation::Store,
                0,
                ordinal,
            )?]);
        }
        REMOVAL_APPENDED => (member(r.r15, r.r12, Remove)?, Write::Append(r.rbx as u32)),
        COOLDOWN_APPENDED => {
            let (timer, ordinal) = cooldown(game, r.r12)?;
            let index: i32 = game.field(local(r.rbp, TAKEN_TIMER_INDEX_LOCAL)?, 0)?;
            let write = if index < 0 {
                Write::Append(ordinal)
            } else {
                Write::Move(ordinal, 0)
            };
            (timer, write)
        }
        TAKEN_TIMER_ERASED => {
            let pointer = removal_slot(game, r.r12, r.rdx as u32)?;
            if pointer == 0 {
                return Ok(Vec::new());
            }
            (member(r.r12, pointer, Remove)?, Write::Erase(SWAP))
        }
        REMOVAL_FINISHED => {
            let pointer = removal_slot(game, r.r15, r.rbx as u32)?;
            if pointer == 0 {
                let (timer, ordinal) = cooldown(game, r.r15)?;
                (timer, Write::Move(ordinal, ITERATION))
            } else {
                (
                    member(r.r15, pointer, Remove)?,
                    Write::Erase(SWAP | ITERATION),
                )
            }
        }
        MISSION_EXPIRED => (member(r.r12, r.rbx, Timed)?, Write::Erase(SWAP | ITERATION)),
        TARGETED_ERASED => (member(r.r15, r.r12, Targeted)?, Write::Erase(0)),
        TARGETED_MISSION_ERASED => (member(r.r15, r.r12, TargetedTimed)?, Write::Erase(0)),
        COOLDOWN_CLEARED => (member(r.rdi, r.rcx, ReEnable)?, Write::Erase(0)),
        REMOVAL_CLEARED => (member(r.rdi, r.rcx, Remove)?, Write::Erase(0)),
        COOLDOWN_TICK => (member(r.r14, r.rsi, ReEnable)?.tick(r.rax)?, Write::Update),
        REMOVAL_TICK => (member(r.r15, r.rcx, Remove)?.tick(r.rsi)?, Write::Update),
        MISSION_DISPLAY_TICK
        | MISSION_FAILED_TICK
        | MISSION_COOLDOWN_TICK
        | MISSION_TIMEOUT_TICK => (member(r.r12, r.rbx, Timed)?.tick(r.rcx)?, Write::Update),
        TARGETED_DISPLAY_TICK | TARGETED_COOLDOWN_TICK => {
            (member(r.r15, r.r13, Targeted)?.tick(r.rcx)?, Write::Update)
        }
        TARGETED_MISSION_COOLDOWN_TICK
        | TARGETED_MISSION_FAILED_TICK
        | TARGETED_MISSION_DISPLAY_TICK
        | TARGETED_MISSION_TIMEOUT_TICK => {
            let status = game.field(local(r.rbp, TARGETED_STATUS_LOCAL)?, 0)?;
            (
                member(status, r.r15, TargetedTimed)?.tick(r.rcx)?,
                Write::Update,
            )
        }
        _ => {
            let (decision, source) = super::read(game, state, r, site)?;
            let write = match site {
                MISSION_APPENDED => Write::Append(
                    (r.r15 as u32)
                        .checked_sub(1)
                        .ok_or("empty native mission append")?,
                ),
                TARGETED_APPENDED | TARGETED_MISSION_APPENDED => Write::Append(r.rbx as u32),
                COOLDOWN_EXPIRED => Write::Erase(SWAP | ITERATION),
                _ => Write::Update,
            };
            return Ok(vec![decision.write(game, state, source, write)?]);
        }
    };
    Ok(vec![decision.write(
        game,
        state,
        Source::ScriptState,
        write,
    )?])
}
