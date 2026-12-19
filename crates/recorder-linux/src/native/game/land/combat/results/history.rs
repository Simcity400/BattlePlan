use super::super::MANAGER;
use super::{CURRENT_DATE, CURRENT_GAME, Game, LandResults, Result, cgame_state};
use crate::native::game::Block;
use engine_sites::Rva;

const HISTORY: usize = 0x28;
const TAIL: usize = 16;
const HISTORY_LIST: Rva = Rva(0x4428750);
const RESULT: Rva = Rva(0x44286f0);
const LAND: u32 = 1;
const NAVAL: u32 = 2;
const PREVIOUS: usize = 0x30;
const NEXT: usize = 0x38;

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
        match game.pointer(state, cgame_state::COMBATS + HISTORY + TAIL) {
            Ok(tail) => self.history_tail = tail,
            Err(reason) => self.fail(reason),
        }
    }

    pub(in crate::native) fn finish(&mut self, game: &Game) {
        match self.check_history(game) {
            Ok(hour) => self.history_hour = Some(hour),
            Err(reason) => self.fail(reason),
        }
    }

    fn check_history(&self, game: &Game) -> Result<i32> {
        let hour = game.field::<i32>(self.state, CURRENT_DATE + 8)?;
        let manager = self
            .state
            .checked_add(cgame_state::COMBATS)
            .ok_or("native combat manager overflow")?;
        game.check(manager, MANAGER, "native combat manager type mismatch")?;
        let list = Block::<32>(game.field(manager, HISTORY)?);
        let head = list.pointer(8)?;
        let mut current = list.pointer(TAIL)?;
        let count = list.field::<u32>(24)?;
        if list.pointer(0)? != game.site(HISTORY_LIST)?
            || (count == 0) != (head == 0)
            || (count == 0) != (current == 0)
        {
            return Err("native combat history header invalid");
        }
        let mut next = 0;
        let mut results = self.results.iter().rev();
        for remaining in (0..count).rev() {
            if current == self.history_tail {
                break;
            }
            let node = Block::<64>::read(game, current)?;
            let previous = node.pointer(PREVIOUS)?;
            let end = node.field::<i32>(0x10)?;
            if node.pointer(0)? != game.site(RESULT)?
                || node.pointer(NEXT)? != next
                || (remaining == 0) != (current == head)
                || (remaining == 0) != (previous == 0)
                || end > hour
            {
                return Err("native combat history entry invalid");
            }
            if end < hour.saturating_sub(1) {
                break;
            }
            match node.field::<u32>(0x20)? {
                LAND => {
                    let row = results
                        .next()
                        .ok_or("native land history has an unobserved finalizer")?;
                    if row.end_hour != end
                        || row.province != node.field::<u32>(0x2c)?
                        || row.history_countries
                            != [node.field::<u32>(0x24)?, node.field::<u32>(0x28)?]
                    {
                        return Err("native land history differs from finalizer");
                    }
                }
                NAVAL => {}
                _ => return Err("native combat history class unsupported"),
            }
            next = current;
            current = previous;
        }
        if results.next().is_some() {
            return Err("native land finalizer missing from combat history");
        }
        Ok(hour)
    }
}
