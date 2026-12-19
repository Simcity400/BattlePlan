mod damage;
mod edges;
mod history;
mod output;
mod wipe;

use super::{
    BORDER_SIDE, Game, IS_ATTACKER, LAND_SIDE, Result, cgame_state, combat, details, progress, side,
};
use crate::native::game::{CURRENT_DATE, CURRENT_GAME, appearance::COUNTRY_DATABASE};
use engine_land_inputs::land_events;
use engine_native::cunit;
pub(in crate::native) use output::Output;
use replay_data::rows::{
    CombatLogObserverRow, DestroyedDivisionsRow, LandCombatResultsRow, LandResultSide,
};

const OUTCOME: usize = 0x4b0;
const PROGRESS: usize = 0x430;
const BORDER_END_FLAGS: usize = 0xd1;

#[derive(Default)]
pub(in crate::native) struct LandResults {
    state: usize,
    prepared: Option<Result<Pending>>,
    pending: Option<Pending>,
    results: Vec<LandCombatResultsRow>,
    history_hour: Option<i32>,
    observers: Vec<CombatLogObserverRow>,
    edges: edges::Edges,
    hits: damage::Hits,
    destroyed: Vec<DestroyedDivisionsRow>,
    wipe_failure: Option<&'static str>,
    failure: Option<&'static str>,
    lost: u64,
}

struct Pending {
    combat: usize,
    sides: [usize; 2],
    dispatch: bool,
    stack: u64,
    row: LandCombatResultsRow,
}

impl LandResults {
    pub(in crate::native) fn begin(&mut self, game: &Game, state: usize) {
        if self.state != 0
            || game
                .site(CURRENT_GAME)
                .and_then(|site| game.pointer(site, 0))
                != Ok(state)
        {
            self.fail("native land result interval changed game");
        }
        self.state = state;
    }

    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
        self.lost = self.lost.saturating_add(1);
    }

    pub(in crate::native) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(in crate::native) fn border_pending(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.row.border_war)
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn prepare(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        self.prepared = Some(Pending::read(
            game,
            self.state,
            regs.rbx as usize,
            regs.rcx as u8 == 0,
        ));
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        if self.pending() || regs.rbx != regs.rdi {
            self.fail("native land finalizer nested or changed combat");
            return;
        }
        let result = self
            .prepared
            .take()
            .unwrap_or(Err("native land result participants missing"))
            .and_then(|pending| pending.before(game, regs.rdi as usize, regs.rsp));
        match result {
            Ok(pending) => self.pending = Some(pending),
            Err(reason) => self.fail(reason),
        }
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn border(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let Some(pending) = self.pending.as_mut() else {
            self.fail("native border verdict without pending combat");
            return;
        };
        if !pending.row.border_war
            || regs.rbp.checked_add(16) != Some(pending.stack)
            || (regs.rbp as usize)
                .checked_sub(0x38)
                .and_then(|slot| game.pointer(slot, 0).ok())
                != Some(pending.combat)
        {
            self.fail("native border verdict differs from pending combat");
            return;
        }
        let flags = pending.row.border_end_flags;
        let terminating = if flags == [0; 3] {
            [regs.rbx as u8, regs.rax as u8]
        } else {
            [255; 2]
        };
        match land_events::border_winners(flags, terminating) {
            Ok(winners) => {
                pending.row.winners = winners;
                pending.row.border_terminating = terminating;
            }
            Err(reason) => self.fail(reason),
        }
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let Some(pending) = self.pending.take() else {
            self.fail("native land finalizer return lacked a combat");
            return;
        };
        match pending.finish(game, self.state, regs.rbx as usize, regs.rsp) {
            Ok((row, observers)) => {
                self.results.push(row);
                self.observers.extend(observers);
            }
            Err(reason) => self.fail(reason),
        }
    }
}

impl Pending {
    fn read(game: &Game, state: usize, pointer: usize, dispatch: bool) -> Result<Self> {
        let (entry, class) = game.battle(pointer)?;
        if !matches!(class, LAND_SIDE | BORDER_SIDE) {
            return Err("native land verdict has unexpected side type");
        }
        let countries = game.array(state, cgame_state::COUNTRY_LINKS, 4)?.count;
        let provinces = game.array(state, cgame_state::PROVINCES, 8)?;
        let sides = [
            game.pointer(pointer, combat::ATTACKER)?,
            game.pointer(pointer, combat::DEFENDER)?,
        ];
        let participants = |index: usize| {
            let side = sides[index];
            game.check(side, class, "native land result side mismatch")?;
            if game.pointer(side, side::COMBAT)? != pointer
                || game.field::<u8>(side, IS_ATTACKER)? != u8::from(index == 0)
            {
                return Err("native land result side identity mismatch");
            }
            let units = game.pointers(side, side::UNITS)?;
            for &unit in &units {
                if game.unit(unit)?.1 != 0 {
                    return Err("native land result participant class unsupported");
                }
            }
            let leader = details::commander(game, &units)?.pointer;
            Ok(LandResultSide {
                commander: if leader == 0 {
                    0
                } else {
                    game.commander_handle(leader)?
                },
                countries: progress::country_set(game, side, side::COUNTRIES, countries)?,
                secondary_countries: progress::country_set(
                    game,
                    side,
                    side::SECONDARY_COUNTRIES,
                    countries,
                )?,
                outcome_flags: game.field(side, OUTCOME)?,
                ..Default::default()
            })
        };
        Ok(Self {
            combat: pointer,
            sides,
            dispatch,
            stack: 0,
            row: LandCombatResultsRow {
                combat: entry.combat,
                province: game.province_id(game.pointer(pointer, combat::PROVINCE)?, provinces)?,
                end_hour: game.field(state, CURRENT_DATE + 8)?,
                border_war: entry.kind == cunit::COMBAT_BORDER_WAR,
                border_terminating: [255; 2],
                sides: [participants(0)?, participants(1)?],
                ..Default::default()
            },
        })
    }

    fn validate(&self, game: &Game, pointer: usize) -> Result<()> {
        if pointer != self.combat
            || game.battle(pointer)?.0.combat != self.row.combat
            || game.pointer(pointer, combat::ATTACKER)? != self.sides[0]
            || game.pointer(pointer, combat::DEFENDER)? != self.sides[1]
        {
            return Err("native land result combat changed before publication");
        }
        Ok(())
    }

    fn verdict(&mut self, game: &Game) -> Result<()> {
        for (side, pointer) in self.row.sides.iter_mut().zip(self.sides) {
            side.outcome_flags = game.field(pointer, OUTCOME)?;
            side.progress = game.field(pointer, PROGRESS)?;
        }
        Ok(())
    }

    fn before(mut self, game: &Game, pointer: usize, stack: u64) -> Result<Self> {
        self.validate(game, pointer)?;
        self.stack = stack;
        self.row.day = game.field(pointer, combat::DAY)?;
        self.row.duration = game.field(pointer, combat::DURATION)?;
        let prior = self.row.sides.each_ref().map(|side| side.outcome_flags);
        self.verdict(game)?;
        let flags = self.row.sides.each_ref().map(|side| side.outcome_flags);
        if self.dispatch {
            let winner = match (flags[0] & 2, flags[1] & 2) {
                (2, 0) if prior[0] & 2 == 0 => 1,
                (0, 2) if prior[1] & 2 == 0 => 2,
                _ => return Err("native land on-action winner unobserved"),
            };
            self.row.on_action_winners = Some(winner);
        }
        if self.row.border_war {
            self.row.border_end_flags = game.field(pointer, BORDER_END_FLAGS)?;
            self.row.winners = u8::MAX;
        } else {
            self.row.winners =
                land_events::winners(flags, self.row.sides.each_ref().map(|side| side.progress));
        }
        Ok(self)
    }

    fn finish(
        mut self,
        game: &Game,
        state: usize,
        pointer: usize,
        stack: u64,
    ) -> Result<(LandCombatResultsRow, Vec<CombatLogObserverRow>)> {
        self.validate(game, pointer)?;
        if self.stack != stack || self.row.winners > 3 {
            return Err("native land result return or verdict missing");
        }
        if self.row.border_war {
            self.verdict(game)?;
        }
        let tags = game.array(state, cgame_state::COUNTRY_TAGS, 32)?;
        for (index, side) in self.sides.into_iter().enumerate() {
            self.row.losses[index] = progress::side_losses(game, side)?;
            let countries = progress::country_set(game, side, side::COUNTRIES, tags.count)?;
            let country = countries.first().copied().unwrap_or(0);
            let source = if country == 0 {
                let database = game.pointer(game.site(COUNTRY_DATABASE)?, 0)?;
                game.array(database, 0, 32)?
            } else {
                tags
            };
            let address = source
                .element(country, 32)
                .ok_or("native land result history tag missing")?;
            self.row.history_countries[index] = country;
            self.row.history_tags[index] = game.text(address)?;
        }
        let mut observers =
            game.combat_log_observers(std::iter::once((self.row.combat, self.sides)))?;
        for (ordinal, observer) in observers.iter_mut().enumerate() {
            observer.ordinal = ordinal as u64;
        }
        Ok((self.row, observers))
    }
}
