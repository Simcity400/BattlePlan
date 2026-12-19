use super::{
    Choice, Game, Result, Rva, World,
    decisions::{IGNORED_STRIDE, IGNORED_TOKENS, marker},
    lifecycle::owner,
};
use crate::native::game::{
    CAMPAIGN_SEED, CURRENT_DATE,
    politics::decisions::{RANDOM_ITEM, TARGETED},
};
use engine_decisions::{
    cdecision_status::{self as status, Container},
    ctargeted_decision as targeted, decision_runtime,
};
use engine_native_parts::cpolitical_status_layout::POLITICAL_POWER;
use engine_sites::linux::candidates::*;
use libc::user_regs_struct as Registers;
use replay_data::event_feed_rows::decisions::{
    ALL, CLEAR_ALL_CANDIDATES, DecisionChange, IGNORED, Operation, REMOVE_REQUESTED,
};

const DEFINITION_STATUS_LOCAL: usize = 0x38;
const RANDOM_STATUS_LOCAL: usize = 0x30;

#[derive(Default)]
pub(super) struct Observer {
    finalizing: Vec<u64>,
    token: Option<TokenWrite>,
    target: Option<TargetWrite>,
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
            FINALIZE => {
                let country = owner(game, regs.rdi)?;
                let world = World::read(game, state)?;
                let actor = world.country_object(country)?;
                let hour = game.field(state, CURRENT_DATE + 8)?;
                let choices = world.candidate_choices(regs.rdi as usize, actor, hour)?;
                self.finalizing.push(regs.rdi);
                Ok(choices)
            }
            FINALIZED => {
                if self.finalizing.pop() != Some(regs.r12) {
                    return Err("native decision finalization owner differs");
                }
                finalized(game, state, regs.r12)
            }
            RANDOM_INCREMENTED | STATUS_RANDOM_INCREMENTED => {
                Ok(vec![increment(game, state, regs, site)?])
            }
            IGNORE_TOKEN | UNIGNORE_TOKEN => {
                if self.token.is_some() {
                    return Err("overlapping native ignored decision writes");
                }
                self.token = Some(TokenWrite::begin(game, regs, site)?);
                Ok(Vec::new())
            }
            TOKEN_STORED | IGNORE_ALL_TOKEN_STORED => match self.token.take() {
                Some(write) => write.finish(game, state, regs),
                None if site == IGNORE_ALL_TOKEN_STORED => Ok(Vec::new()),
                None => Err("native ignored decision write missing entry"),
            },
            IGNORE_ALL_TARGET | IGNORE_TARGET | REQUEST_REMOVAL => {
                if self.target.is_some() {
                    return Err("overlapping native targeted decision writes");
                }
                self.target = Some(TargetWrite::begin(game, regs, site)?);
                Ok(Vec::new())
            }
            IGNORE_ALL_TARGET_STORED | TARGET_STORED | REMOVAL_REQUESTED => {
                match self.target.take() {
                    Some(write) => write.finish(game, state, site),
                    None if site != REMOVAL_REQUESTED => Ok(Vec::new()),
                    None => Err("native decision removal request missing entry"),
                }
            }
            _ => Err("unknown native decision candidate site"),
        }
    }

    pub(super) fn settled(&self) -> bool {
        self.finalizing.is_empty() && self.token.is_none() && self.target.is_none()
    }
}

fn finalized(game: &Game, state: usize, status: u64) -> Result<Vec<Choice>> {
    let country = owner(game, status)?;
    let actor = World::read(game, state)?.country_object(country)?;
    let hour = game.field(state, CURRENT_DATE + 8)?;
    let mut rebuild = DecisionChange::new(Operation::Rebuild, 3);
    rebuild.political_power = Some(game.field(game.political_status(country)?, POLITICAL_POWER)?);
    let mut choice = marker(hour, actor, rebuild);
    let script = choice.event.script.as_mut().unwrap();
    script.days = Some(game.field(state, CAMPAIGN_SEED)?);
    script.lifecycle = Some(i32::from(
        game.field::<u8>(game.site(ADMISSION_OVERRIDE)?, 0)? != 0,
    ));
    let mut clear = DecisionChange::new(Operation::Candidate, 0);
    clear.flags = ALL | CLEAR_ALL_CANDIDATES;
    Ok(vec![choice, marker(hour, actor, clear)])
}

fn increment(game: &Game, state: usize, regs: &Registers, site: Rva) -> Result<Choice> {
    let (offset, item) = if site == RANDOM_INCREMENTED {
        (DEFINITION_STATUS_LOCAL, regs.r15 as usize)
    } else {
        (RANDOM_STATUS_LOCAL, regs.rbx as usize)
    };
    let local = (regs.rbp as usize)
        .checked_sub(offset)
        .ok_or("invalid native decision random frame")?;
    let country = owner(game, game.field(local, 0)?)?;
    let actor = World::read(game, state)?.country_object(country)?;
    game.check(
        item,
        RANDOM_ITEM,
        "native decision random item type mismatch",
    )?;
    let definition = game.pointer(item, status::RANDOM_ITEM_DEFINITION)?;
    let mut change = DecisionChange::new(Operation::RandomIncrement, 0);
    change.ordinal = game.field(item, status::RANDOM_ITEM_TARGET)?;
    let mut choice = marker(game.field(state, CURRENT_DATE + 8)?, actor, change);
    choice.token = game.decision_token(definition)?;
    Ok(choice)
}

struct TokenWrite {
    stack: u64,
    country: usize,
    before: u32,
    ignored: bool,
    token: Vec<u8>,
}

impl TokenWrite {
    fn count(game: &Game, country: usize) -> Result<u32> {
        Ok(game.array(country, IGNORED_TOKENS, IGNORED_STRIDE)?.count)
    }

    fn begin(game: &Game, regs: &Registers, site: Rva) -> Result<Self> {
        let country = (regs.rdi as usize)
            .checked_sub(IGNORED_TOKENS - 8)
            .ok_or("invalid native ignored decision owner")?;
        Ok(Self {
            stack: regs.rsp,
            country,
            before: Self::count(game, country)?,
            ignored: site == IGNORE_TOKEN,
            token: game.text(regs.rsi as usize)?,
        })
    }

    fn finish(self, game: &Game, state: usize, regs: &Registers) -> Result<Vec<Choice>> {
        if self.stack.checked_add(8) != Some(regs.rsp) {
            return Err("native ignored decision frame differs");
        }
        let after = Self::count(game, self.country)?;
        if self.before == after {
            return Ok(Vec::new());
        }
        if self.ignored != (after > self.before) {
            return Err("native ignored decision count differs");
        }
        let actor = World::read(game, state)?.country_object(self.country)?;
        let mut change = DecisionChange::new(Operation::Ignore, 0);
        change.flags = u8::from(self.ignored) * IGNORED;
        let mut choice = marker(game.field(state, CURRENT_DATE + 8)?, actor, change);
        choice.token = self.token;
        Ok(vec![choice])
    }
}

struct TargetWrite {
    status: u64,
    object: usize,
    before: u8,
    returned: Rva,
}

impl TargetWrite {
    fn begin(game: &Game, regs: &Registers, site: Rva) -> Result<Self> {
        let (status, object, offset, returned) = match site {
            IGNORE_TARGET => (regs.r13, regs.rax, targeted::IGNORE, TARGET_STORED),
            IGNORE_ALL_TARGET => (
                regs.r14,
                regs.r13,
                targeted::IGNORE,
                IGNORE_ALL_TARGET_STORED,
            ),
            REQUEST_REMOVAL => (
                regs.rbx,
                regs.rax,
                decision_runtime::REMOVE_REQUESTED,
                REMOVAL_REQUESTED,
            ),
            _ => return Err("unknown native targeted decision write"),
        };
        Ok(Self {
            status,
            object: object as usize,
            before: game.field(object as usize, offset)?,
            returned,
        })
    }

    fn finish(self, game: &Game, state: usize, site: Rva) -> Result<Vec<Choice>> {
        if site != self.returned || self.before > 1 {
            return Err("native targeted decision write differs");
        }
        let (row, definition) = status::member(
            game,
            self.object,
            game.site(TARGETED)?,
            Container::Targeted,
            0,
        )?;
        let removal = site == REMOVAL_REQUESTED;
        let after = if removal {
            game.field(self.object, decision_runtime::REMOVE_REQUESTED)?
        } else {
            row.ignore
        };
        if removal && after != 1 {
            return Err("native targeted decision removal was not requested");
        }
        if self.before == after {
            return Ok(Vec::new());
        }
        let world = World::read(game, state)?;
        let actor = world.country_object(owner(game, self.status)?)?;
        let (container, id) = game
            .decision_ids()
            .member(actor.id, self.object, definition)?;
        let operation = if removal {
            Operation::Update
        } else {
            Operation::Ignore
        };
        let mut change = DecisionChange::new(operation, container);
        change.flags = row.ignore * IGNORED;
        if removal {
            change.flags |= REMOVE_REQUESTED | game.permanent(definition)?;
        }
        let mut choice = marker(game.field(state, CURRENT_DATE + 8)?, actor, change);
        choice.token = game.decision_token(definition)?;
        let script = choice.event.script.as_mut().unwrap();
        script.instance = Some(id);
        script.country_target = Some(row.country_target);
        script.numeric_target = Some(row.numeric_target as i32);
        if row.country_target as i32 > 0 {
            choice.event.target = world.country(row.country_target)?.0;
        }
        if !removal {
            script.days = Some(row.days);
            script.lifecycle = Some(row.lifecycle);
        }
        Ok(vec![choice])
    }
}
