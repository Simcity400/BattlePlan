mod registry;
use super::{Change, Choice, Game, Result, Rva, Source, World, effects::decision_choice, scope};
use crate::native::game::politics::decisions::{COOLDOWN, STATUS, TARGETED, TIMED};
use engine_decisions::{
    cdecision_status::{self as status, Container},
    ctargeted_decision::SELECTOR_VIEW,
    decision_runtime,
};
use engine_native::ccountry;
use engine_sites::linux::lifecycle::*;
use libc::user_regs_struct as Registers;
use registry::Write;
use replay_data::event_feed_rows::decisions::{
    ALL, IGNORED, ORDINAL, Operation, REMOVE_REQUESTED, SWAP,
};

const IS_MISSION: usize = 0xae8;
const TARGETED_STATUS_LOCAL: usize = 0x40;
const EXTENSION_SCOPE_LOCAL: usize = 0x38;
const CANCEL_DIRTY_FLAG_LOCAL: usize = 0x29;
const SAVED_R15: usize = 8;

#[derive(Default)]
pub(super) struct Observer {
    removals: Vec<Removal>,
}

impl Observer {
    pub(super) fn hit(
        &mut self,
        game: &Game,
        state: usize,
        regs: &Registers,
        site: Rva,
    ) -> Result<Vec<Choice>> {
        match site {
            CLEAR_COOLDOWN | REMOVE_DECISION => {
                if let Some(clear) = self.removals.last()
                    && clear.stack == regs.rsp
                {
                    if site != REMOVE_DECISION
                        || !clear.cooldowns
                        || clear.status != regs.rdi
                        || clear.definition != regs.rsi
                    {
                        return Err("native decision removal tail call differs");
                    }
                } else {
                    self.removals.push(Removal::begin(game, regs, site)?);
                }
                Ok(Vec::new())
            }
            DECISION_REMOVED => self
                .removals
                .pop()
                .ok_or("native decision removal missing entry")?
                .finish(game, state, regs),
            TARGETED_SELECTED if regs.r15 == 0 => Ok(Vec::new()),
            TAKEN_REMOVED | DECISION_EXPIRED => {
                let (decision, flags, ordinal) = if site == TAKEN_REMOVED {
                    (
                        Decision::plain(game, regs.r12, regs.r13)?,
                        ORDINAL | SWAP,
                        regs.r14 as u32,
                    )
                } else {
                    (Decision::plain(game, regs.r15, regs.r13)?, ALL | SWAP, 0)
                };
                Ok(vec![
                    decision.taken(game, state, Operation::Erase, flags, ordinal)?,
                    decision.choice(game, state, Source::DecisionRemoved)?,
                ])
            }
            MISSION_REMOVED => {
                let country = owner(game, regs.r14)?;
                let decision = Decision::member(game, country, regs.rbx, Container::Timed)?;
                if decision.definition != regs.r15 as usize {
                    return Err("native mission removal definition differs");
                }
                Ok(vec![
                    decision.write(game, state, Source::ScriptState, Write::Erase(SWAP))?,
                    Decision::plain(game, regs.r14, regs.r15)?.choice(
                        game,
                        state,
                        Source::DecisionRemoved,
                    )?,
                ])
            }
            _ => registry::read(game, state, regs, site),
        }
    }

    pub(super) fn settled(&self) -> bool {
        self.removals.is_empty()
    }
}

pub(super) fn owner(game: &Game, status: u64) -> Result<usize> {
    game.check(
        status as usize,
        STATUS,
        "native decision status type mismatch",
    )?;
    game.pointer(status as usize, status::COUNTRY)
}

fn local(frame: u64, distance: usize) -> Result<usize> {
    (frame as usize)
        .checked_sub(distance)
        .ok_or("invalid native decision frame")
}

struct Decision {
    definition: usize,
    country: usize,
    member: Option<(usize, status::Row)>,
    lifecycle: Option<i32>,
    days: Option<i32>,
}

impl Decision {
    fn plain(game: &Game, status: u64, definition: u64) -> Result<Self> {
        Ok(Self {
            definition: definition as usize,
            country: owner(game, status)?,
            member: None,
            lifecycle: None,
            days: None,
        })
    }

    fn member(game: &Game, country: usize, instance: u64, kind: Container) -> Result<Self> {
        let instance = instance as usize;
        let class = match kind {
            Container::ReEnable | Container::Remove => COOLDOWN,
            Container::Timed => TIMED,
            Container::Targeted | Container::TargetedTimed => TARGETED,
        };
        let (row, definition) = status::member(game, instance, game.site(class)?, kind, 0)?;
        Ok(Self {
            definition,
            country,
            member: Some((instance, row)),
            lifecycle: (class != COOLDOWN).then_some(row.lifecycle),
            days: Some(row.days),
        })
    }

    fn choice(&self, game: &Game, state: usize, source: Source) -> Result<Choice> {
        decision_choice(
            game,
            state,
            self.definition,
            self.country,
            self.member.and_then(|(instance, row)| {
                matches!(
                    row.container,
                    Container::Targeted | Container::TargetedTimed
                )
                .then_some(instance + SELECTOR_VIEW)
            }),
            source,
            (self.lifecycle, self.days),
        )
    }

    fn write(&self, game: &Game, state: usize, source: Source, write: Write) -> Result<Choice> {
        let (object, row) = self.member.ok_or("native decision writer has no member")?;
        let mut choice = self.choice(game, state, source)?;
        let script = choice.event.script.as_mut().unwrap();
        let mut flags = game.permanent(self.definition)?;
        if matches!(
            row.container,
            Container::Targeted | Container::TargetedTimed
        ) {
            let requested: u8 = game.field(object, decision_runtime::REMOVE_REQUESTED)?;
            if requested > 1 {
                return Err("invalid native targeted decision removal request");
            }
            flags |= (row.ignore * IGNORED) | (requested * REMOVE_REQUESTED);
            script.numeric_target = Some(row.numeric_target as i32);
        }
        let (instance, mut change) = write.apply(
            game,
            choice.event.actor.id,
            object,
            self.definition,
            row.container,
        )?;
        change.flags |= flags;
        script.instance = Some(instance);
        script.change = Some(Change::Decision(change));
        Ok(choice)
    }
}

fn read(game: &Game, state: usize, r: &Registers, site: Rva) -> Result<(Decision, Source)> {
    use Source::{
        DecisionActivated, DecisionCancelled, DecisionCompleted, DecisionDurationChanged,
        DecisionReenabled, DecisionRemoved, DecisionTimedOut,
    };

    let timed =
        |status, instance| Decision::member(game, owner(game, status)?, instance, Container::Timed);
    let targeted = |status, instance| {
        Decision::member(game, owner(game, status)?, instance, Container::Targeted)
    };
    let targeted_mission = || {
        let status = game.field(local(r.rbp, TARGETED_STATUS_LOCAL)?, 0)?;
        Decision::member(game, owner(game, status)?, r.r15, Container::TargetedTimed)
    };

    Ok(match site {
        MISSION_APPENDED => (timed(r.r13, r.r12)?, DecisionActivated),
        MISSION_REACTIVATED => (timed(r.r13, r.rbx)?, DecisionActivated),
        TARGETED_APPENDED => (targeted(r.r15, r.r14)?, DecisionActivated),
        TARGETED_MISSION_APPENDED => (
            Decision::member(game, owner(game, r.r15)?, r.r14, Container::TargetedTimed)?,
            DecisionActivated,
        ),
        TARGETED_REACTIVATED => {
            let mut decision = targeted(r.r12, r.rbx)?;
            if game.field::<u8>(decision.definition, IS_MISSION)? == 0 {
                decision.days = None;
            }
            (decision, DecisionActivated)
        }
        MISSION_COMPLETED | MISSION_TIMED_OUT | TARGETED_COMPLETED | TARGETED_TIMED_OUT => {
            let mut decision = if matches!(site, MISSION_COMPLETED | MISSION_TIMED_OUT) {
                timed(r.r12, r.rbx)?
            } else {
                targeted_mission()?
            };
            decision.days = None;
            let source = if matches!(site, MISSION_COMPLETED | TARGETED_COMPLETED) {
                DecisionCompleted
            } else {
                DecisionTimedOut
            };
            (decision, source)
        }
        MISSION_DISPLAY_DAYS | MISSION_DEFAULT_DAYS => {
            let mut decision = timed(r.r12, r.rbx)?;
            decision.days = Some(r.rax as i32);
            (decision, DecisionDurationChanged)
        }
        TARGETED_DEFAULT_DAYS => {
            let mut decision = targeted_mission()?;
            decision.days = Some(r.rax as i32);
            (decision, DecisionDurationChanged)
        }
        TARGETED_COMPLETION_DAYS => (targeted_mission()?, DecisionDurationChanged),
        TARGETED_TIMEOUT_OR_CANCEL_DAYS => {
            let decision = targeted_mission()?;
            let source = match decision.lifecycle {
                Some(1) => DecisionDurationChanged,
                Some(2) => DecisionCancelled,
                _ => return Err("native targeted mission terminal state differs"),
            };
            (decision, source)
        }
        MISSION_RETIRED | TARGETED_RETIRED => {
            let country = local(r.r12, ccountry::ID)?;
            if site == TARGETED_RETIRED {
                let decision = Decision::member(game, country, r.r15, Container::Targeted)?;
                return Ok((decision, DecisionRemoved));
            }
            let decision = Decision::member(game, country, r.r15, Container::Timed)?;
            let caller = game.field(r.rbp as usize, 0)?;
            let source = if r.r14 as usize == local(caller, CANCEL_DIRTY_FLAG_LOCAL)? {
                DecisionCancelled
            } else if r.r14 == game.field::<u64>(local(r.rbp, SAVED_R15)?, 0)? {
                DecisionRemoved
            } else {
                return Err("native mission retirement flag differs");
            };
            (decision, source)
        }
        TARGETED_REENABLED => {
            let mut decision = targeted(r.r15, r.r13)?;
            decision.lifecycle = Some(0);
            (decision, DecisionReenabled)
        }
        TARGETED_MISSION_REENABLED => (targeted_mission()?, DecisionReenabled),
        COOLDOWN_EXPIRED => (
            Decision::member(game, owner(game, r.r14)?, r.rsi, Container::ReEnable)?,
            DecisionReenabled,
        ),
        MISSION_SELECTED => (timed(r.r14, r.r13)?, DecisionDurationChanged),
        TARGETED_SELECTED => (targeted(r.r12, r.r15)?, DecisionDurationChanged),
        EXTEND_MISSION_TIMEOUT | EXTEND_DECISION_REMOVAL => {
            let (reference, kind) = if site == EXTEND_MISSION_TIMEOUT {
                let scope = game.pointer(local(r.rbp, EXTENSION_SCOPE_LOCAL)?, 0)?;
                (game.field(scope, scope::COUNTRY_TAG)?, Container::Timed)
            } else {
                (game.field(r.r15 as usize, 0)?, Container::Remove)
            };
            let country = World::read(game, state)?.country(reference)?.1;
            let mut decision = Decision::member(game, country, r.rdi, kind)?;
            decision.days = decision.days.map(|days| days.wrapping_add(r.rsi as i32));
            (decision, DecisionDurationChanged)
        }
        _ => return Err("unknown native decision lifecycle site"),
    })
}

struct Removal {
    stack: u64,
    status: u64,
    definition: u64,
    cooldowns: bool,
    before: [u32; 3],
}

impl Removal {
    fn begin(game: &Game, regs: &Registers, site: Rva) -> Result<Self> {
        let cooldowns = site == CLEAR_COOLDOWN;
        owner(game, regs.rdi)?;
        Ok(Self {
            stack: regs.rsp,
            status: regs.rdi,
            definition: regs.rsi,
            cooldowns,
            before: Self::counts(game, regs.rdi, cooldowns)?,
        })
    }

    fn counts(game: &Game, status: u64, cooldowns: bool) -> Result<[u32; 3]> {
        let count = |offset| {
            game.array(status as usize, offset, 8)
                .map(|items| items.count)
        };
        let taken = count(status::DECISIONS_TAKEN)?;
        if cooldowns {
            Ok([taken, count(status::REMOVE)?, count(status::RE_ENABLE)?])
        } else {
            Ok([taken, 0, 0])
        }
    }

    fn finish(self, game: &Game, state: usize, regs: &Registers) -> Result<Vec<Choice>> {
        if regs.rbp.checked_add(8) != Some(self.stack) || regs.r14 != self.status {
            return Err("native decision removal frame differs");
        }
        let after = Self::counts(game, self.status, self.cooldowns)?;
        let (removed, reenabled) = status::removal_edges(self.before, after)?;
        let decision = Decision::plain(game, self.status, self.definition)?;
        let mut events = Vec::new();
        if self.before[0] > after[0] {
            events.push(decision.taken(game, state, Operation::Erase, ALL, 0)?);
        }
        for _ in 0..removed {
            events.push(decision.choice(game, state, Source::DecisionRemoved)?);
        }
        for _ in 0..reenabled {
            events.push(decision.choice(game, state, Source::DecisionReenabled)?);
        }
        Ok(events)
    }
}
