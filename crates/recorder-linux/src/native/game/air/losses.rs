mod validation;
pub(in crate::native) use validation::LossOutput;

use super::{Game, Result, cgame_state, cstrategic_air};
use engine_air_history::air_loss_sites;
use replay_data::rows::AirLossEventRow;

#[derive(Default)]
pub(in crate::native) struct AirLosses {
    pending: Option<Pending>,
    events: Vec<Event>,
    failure: Option<&'static str>,
}

struct Event {
    owner_slot: u32,
    row: AirLossEventRow,
}

struct Pending {
    state: usize,
    owner_slot: u32,
    game_hour: i32,
    count: i32,
    opponent: Option<u32>,
    stack: u64,
    frame: u64,
    record: usize,
    before: air_loss_sites::Snapshot,
}

impl AirLosses {
    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        if self.pending.is_some() {
            self.fail("nested native air loss counter update");
        }
        if self.failure.is_none() {
            match Pending::read(game, regs, state) {
                Ok(pending) => self.pending = Some(pending),
                Err(reason) => self.fail(reason),
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        if self.failure.is_some() {
            return;
        }
        let Some(pending) = self.pending.take() else {
            self.fail("native air loss update missing its first counter");
            return;
        };
        match pending.finish(game, regs) {
            Ok(event) if event.row.amount_raw != 0 => self.events.push(event),
            Ok(_) => {}
            Err(reason) => self.fail(reason),
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Pending {
    fn read(game: &Game, regs: &libc::user_regs_struct, state: usize) -> Result<Self> {
        use crate::native::game::{CURRENT_DATE, CURRENT_GAME};
        use engine_sites::linux::{AIR_LOSS_CREDIT_RETURN, AIR_LOSS_OWN_RETURN};

        let frame = regs.rbp as usize;
        let caller = game.pointer(frame, 0)?;
        let credited = match game.image.which(game.pointer(frame, 8)?) {
            Some(AIR_LOSS_OWN_RETURN) => false,
            Some(AIR_LOSS_CREDIT_RETURN) => true,
            _ => return Err("unrecognised native air loss caller"),
        };
        let saved = frame.checked_sub(0x28).ok_or("invalid native loss frame")?;
        let opponent = caller
            .checked_sub(0x50)
            .ok_or("invalid native loss dispatcher")?;
        let tags = [game.pointer(saved, 0)?, game.pointer(opponent, 0)?];
        let owner = game.field::<u32>(tags[usize::from(credited)], 0)?;
        let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let owner_slot = game.air_slot(links, owner)?;
        let manager = game.pointer(state, super::AIR_MANAGER)?;
        game.check(manager, super::MANAGER, "native air loss manager mismatch")?;
        let owners = game.array(manager, super::COUNTRY_LIST, 8)?;
        let address = owners
            .element(owner_slot, 8)
            .ok_or("native air loss owner outside roster")?;
        let air = game.pointer(address, 0)?;
        game.check(
            air,
            super::COUNTRY_AIR,
            "native air loss owner type mismatch",
        )?;
        let country = game.field(air, cstrategic_air::COUNTRY)?;
        if owner_slot == 0
            || game.air_slot(links, country)? != owner_slot
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != state
        {
            return Err("native air loss owner or session changed");
        }
        let region = game.pointer(saved, if credited { 0x18 } else { 8 })?;
        let regions = game.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let region = game
            .mission_region(region, regions)?
            .ok_or("native air loss region absent")?;
        let family = regs.r14 as u32;
        let cause = game.field::<i32>(frame, 0x10)?;
        let fields = air_loss_sites::selected_indices(family, cause)?;
        let count = regs.r15 as i32;
        if regs.rdi != regs.r13
            || regs.rsi != regs.rbx
            || !air_loss_sites::FAMILY_BASES.contains(&family)
            || cause < 0
            || fields[1] != regs.rdx as u32
            || i64::from(count) * 100_000 != regs.rbx as i64
        {
            return Err("native air loss writer arguments mismatch");
        }
        let before = air_loss_sites::before_located(
            game,
            air,
            region,
            u8::from(credited),
            cause,
            family,
            || Ok(country),
            |site| game.air_history_site(site),
        )?;
        Ok(Self {
            state,
            owner_slot,
            game_hour: game.field(state, CURRENT_DATE + 8)?,
            count,
            opponent: air_loss_sites::opponent(game, tags, before.enemy)?,
            stack: regs.rsp,
            frame: regs.rbp,
            record: regs.r13 as usize,
            before,
        })
    }

    fn finish(self, game: &Game, regs: &libc::user_regs_struct) -> Result<Event> {
        if self.frame != regs.rbp || self.stack != regs.rsp || self.record != regs.r13 as usize {
            return Err("native air loss record changed during counter update");
        }
        let change = air_loss_sites::after_record(
            game,
            game.site(crate::native::game::CURRENT_GAME)?,
            self.state,
            &self.before,
            self.record,
        )?;
        let family_base = self.before.family_base;
        let amount_raw = air_loss_sites::validate_delta(&change, family_base, self.count)?;
        Ok(Event {
            owner_slot: self.owner_slot,
            row: AirLossEventRow {
                id: 0,
                game_hour: self.game_hour,
                country: change.country,
                region: change.region,
                native_cause: change.cause as u32,
                family_base,
                credited_enemy: change.enemy != 0,
                amount_raw,
                opponent: self.opponent,
                daily_slot: change.daily_slot,
            },
        })
    }
}
