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
    event: Event,
    stack: u64,
    frame: u64,
    record: usize,
    values: usize,
    fields: [u32; 2],
    before: [i64; 2],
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
        if let Err(reason) = pending.check(game, regs) {
            self.fail(reason);
        } else if pending.event.row.amount_raw != 0 {
            self.events.push(pending.event);
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Pending {
    fn counters(game: &Game, values: usize, [family, cause]: [u32; 2]) -> Result<[i64; 2]> {
        Ok([
            game.field(values, family as usize * 8)?,
            game.field(values, cause as usize * 8)?,
        ])
    }

    fn read(game: &Game, regs: &libc::user_regs_struct, state: usize) -> Result<Self> {
        use crate::native::game::{CURRENT_DATE, CURRENT_GAME};
        use engine_air_history::{
            cloop_history as history, loop_history_record_fields as record,
            loop_history_window as window,
        };
        use engine_sites::linux::{AIR_LOSS_CREDIT_RETURN, AIR_LOSS_OWN_RETURN};

        // Both native dispatch calls save the lost wing's country in RBX
        // and the opposing tag in the dispatch frame. R12 and R14 exchange
        // roles between the own-loss and credited-loss calls.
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
        let histories = game.array(air, cstrategic_air::HISTORY_TABLE, 8)?;
        let slot = histories
            .element(region, 8)
            .ok_or("native air loss history slot absent")?;
        let history = game.pointer(slot, 0)?;
        game.check(
            history,
            super::history::HISTORY,
            "native air loss history mismatch",
        )?;
        let daily = game.pointer(history, history::DAILY_WINDOW)?;
        game.check(
            daily,
            super::history::WINDOW,
            "native air loss window mismatch",
        )?;
        let daily_slot = game.field(daily, window::CURRENT_SLOT)?;
        let slots = game.array(daily, window::RECORDS, 8)?;
        let current = slots
            .element(daily_slot, 8)
            .ok_or("native air loss daily slot absent")?;
        let record = regs.r13 as usize;
        if regs.rdi != regs.r13
            || regs.rsi != regs.rbx
            || slots.count != history::DAILY_WINDOW_CAPACITY
            || game.pointer(current, 0)? != record
            || game.pointer(daily, window::RECORD_FIELDS)? != record
            || game.pointer(record, record::HISTORY)? != history
            || game.pointer(daily, window::HISTORY)? != history
        {
            return Err("native air loss current record mismatch");
        }
        let values = game.array(record, record::VALUES, 8)?;
        let family_base = regs.r14 as u32;
        let cause = game.field::<i32>(frame, 0x10)?;
        let fields = air_loss_sites::selected_indices(family_base, cause)?;
        let amount_raw = i64::from(regs.r15 as i32) * 100_000;
        if !air_loss_sites::FAMILY_BASES.contains(&family_base)
            || cause < 0
            || values.count as usize != air_loss_sites::FIELD_COUNT
            || fields[1] != regs.rdx as u32
            || amount_raw != regs.rbx as i64
        {
            return Err("native air loss writer arguments mismatch");
        }
        let row = AirLossEventRow {
            id: 0,
            game_hour: game.field(state, CURRENT_DATE + 8)?,
            country,
            region,
            native_cause: cause as u32,
            family_base,
            credited_enemy: credited,
            amount_raw,
            opponent: air_loss_sites::opponent(game, tags, u8::from(credited))?,
            daily_slot,
        };
        Ok(Self {
            event: Event { owner_slot, row },
            stack: regs.rsp,
            frame: regs.rbp,
            record,
            values: values.data,
            fields,
            before: Self::counters(game, values.data, fields)?,
        })
    }

    fn check(&self, game: &Game, regs: &libc::user_regs_struct) -> Result<()> {
        if self.frame != regs.rbp
            || self.stack != regs.rsp
            || self.record != regs.r13 as usize
            || game.pointer(self.record, 0)? != self.values
        {
            return Err("native air loss record changed during counter update");
        }
        let amount = self.event.row.amount_raw;
        let expected = if self.fields[0] == self.fields[1] {
            amount * 2
        } else {
            amount
        };
        let after = Self::counters(game, self.values, self.fields)?;
        for (old, new) in self.before.into_iter().zip(after) {
            if new.checked_sub(old) != Some(expected) {
                return Err("native air loss counters saturated or changed");
            }
        }
        Ok(())
    }
}
