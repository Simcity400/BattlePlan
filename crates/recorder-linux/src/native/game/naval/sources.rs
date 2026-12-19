use super::{
    Game, INVALID_REFERENCE, Result, Rva, TableId, TableRows,
    results::{RESULT, RESULTS},
};
use crate::native::game::{CURRENT_DATE, land::NAVAL};
use engine_native::{cgame_state, cnaval_combat as combat, cprovince};
use engine_naval_history::cnaval_combat_results as result;
use engine_sites::linux::{NAVAL_COMBAT_RETURN, NAVAL_RESULT_RETURN, NAVAL_STRIKE_RETURNS};
use replay_data::rows::NavalResultSourceRow;
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
use std::collections::HashSet;

const REGISTERED: usize = 0x20;
const PORT_STRIKE: usize = 0xec;
const NAVAL_STRIKE: usize = 0xed;
const RESULT_REGISTERED: usize = 0x10;
const ASSERT_FLAG: Rva = Rva(0x4817e19);

struct Pending {
    frame: usize,
    combat: usize,
    province: u32,
    existing: Option<usize>,
    row: NavalResultSourceRow,
}

#[derive(Default)]
pub(in crate::native) struct NavalResults {
    state: usize,
    previous: HashSet<u64>,
    pending: Option<Pending>,
    entries: Vec<NavalResultSourceRow>,
    failure: Option<&'static str>,
}

impl NavalResults {
    pub(in crate::native) fn begin(&mut self, game: &Game, state: usize) {
        if self.state != 0 {
            self.fail("native naval results interval already open");
            return;
        }
        self.state = state;
        if let Err(reason) = self.roster(game) {
            self.fail(reason);
        }
    }

    fn roster(&mut self, game: &Game) -> Result<()> {
        let invalid = game.field::<u64>(game.site(INVALID_REFERENCE)?, 0)?;
        for pointer in game.slots(self.state, cgame_state::COMBATS + 8)? {
            if pointer == 0 || game.pointer(pointer, 0)? != game.site(NAVAL)? {
                continue;
            }
            let handle = game.field(pointer, combat::HANDLE)?;
            if handle == invalid
                || game.field::<u8>(pointer, REGISTERED)? != 1
                || !self.previous.insert(handle)
            {
                return Err("native naval result combat roster inconsistent");
            }
        }
        Ok(())
    }

    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    pub(in crate::native) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn select(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        if self.pending() {
            self.fail("native naval result selection nested");
            return;
        }
        match self.selection(game, regs.rbp as usize, regs.r15 as usize) {
            Ok(pending) => self.pending = Some(pending),
            Err(reason) => self.fail(reason),
        }
    }

    fn selection(&self, game: &Game, frame: usize, pointer: usize) -> Result<Pending> {
        game.check(pointer, NAVAL, "native naval result combat type mismatch")?;
        let game_hour = game.field(self.state, CURRENT_DATE + 8)?;
        let handle = game.field(pointer, combat::HANDLE)?;
        let invalid = game.field::<u64>(game.site(INVALID_REFERENCE)?, 0)?;
        let registered = flag(game, pointer, REGISTERED)?;
        let port = flag(game, pointer, PORT_STRIKE)?;
        let naval = flag(game, pointer, NAVAL_STRIKE)?;
        if registered == (handle == invalid) || (!registered && !port && !naval) {
            return Err("native naval result combat registration inconsistent");
        }
        // The shared combat finalizer is the only caller of the result writer.
        // A transient strike constructs its combat in the caller's stack frame
        // and finalizes that exact object before returning.
        if game.pointer(frame, 8)? != game.site(NAVAL_RESULT_RETURN)? {
            return Err("unknown native naval result caller");
        }
        let finalizer = game.pointer(frame, 0)?;
        let caller = game.pointer(finalizer, 8)?;
        if registered {
            if caller != game.site(NAVAL_COMBAT_RETURN)? {
                return Err("unknown native naval combat finalizer");
            }
        } else {
            let parent = game.pointer(finalizer, 0)?;
            let mut witnessed = false;
            for (site, offset) in NAVAL_STRIKE_RETURNS.into_iter().zip([0x148, 0x148, 0x160]) {
                if caller == game.site(site)? && parent.checked_sub(offset) == Some(pointer) {
                    witnessed = true;
                }
            }
            if !witnessed {
                return Err("native transient naval strike has no construction witness");
            }
        }
        let province = game.field(game.pointer(pointer, combat::PROVINCE)?, cprovince::ID)?;
        let existing = if port || naval {
            game.naval_merge_target(self.state, province, port, naval)?
        } else {
            None
        };
        Ok(Pending {
            frame,
            combat: pointer,
            province,
            existing,
            row: NavalResultSourceRow {
                game_hour,
                combat: handle,
                merged: existing.is_some(),
                transient: !registered,
                combat_created_hour: (!registered || !self.previous.contains(&handle))
                    .then_some(game_hour),
                ..Default::default()
            },
        })
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn finish(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let Some(pending) = self.pending.take() else {
            self.fail("native naval result finish lacked a selection");
            return;
        };
        match pending.finish(
            game,
            regs.rbp as usize,
            regs.r15 as usize,
            regs.r14 as usize,
        ) {
            Ok(entry) => self.entries.push(entry),
            Err(reason) => self.fail(reason),
        }
    }
}

fn flag(game: &Game, pointer: usize, offset: usize) -> Result<bool> {
    match game.field::<u8>(pointer, offset)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("invalid native naval result flag"),
    }
}

impl Game {
    fn naval_merge_target(
        &self,
        state: usize,
        province: u32,
        port: bool,
        naval: bool,
    ) -> Result<Option<usize>> {
        let entries = self.pointers(state, RESULTS)?;
        let positions = self.result_positions(state, &entries)?;
        let mut best = None;
        for (pointer, (owner, ordinal)) in positions {
            if owner != province || best.is_some_and(|(index, _)| index <= ordinal) {
                continue;
            }
            self.check(pointer, RESULT, "native naval merge target type mismatch")?;
            if (port && flag(self, pointer, result::FLAG_A)?)
                || (naval && flag(self, pointer, result::FLAG_B)?)
            {
                best = Some((ordinal, pointer));
            }
        }
        Ok(best.map(|(_, pointer)| pointer))
    }
}

impl Pending {
    fn finish(
        mut self,
        game: &Game,
        frame: usize,
        combat: usize,
        selected: usize,
    ) -> Result<NavalResultSourceRow> {
        if self.frame != frame
            || self.combat != combat
            || game.field::<u64>(combat, combat::HANDLE)? != self.row.combat
        {
            return Err("native naval result combat changed during write");
        }
        // Only the allocation path replaces r14 with the new result. The
        // merge path leaves the diagnostic flag address in that register.
        let pointer = match self.existing {
            Some(pointer) if selected == game.site(ASSERT_FLAG)? => pointer,
            Some(_) => return Err("native naval merge selection changed"),
            None => selected,
        };
        game.check(pointer, RESULT, "native naval result type mismatch")?;
        let id = game.field(pointer, result::HANDLE)?;
        if !flag(game, pointer, RESULT_REGISTERED)?
            || id == game.field::<u64>(game.site(INVALID_REFERENCE)?, 0)?
            || game.field::<u32>(pointer, result::PROVINCE)? != self.province
            || game.field::<i32>(pointer, result::RESULT_HOUR)? != self.row.game_hour
        {
            return Err("native naval result identity or hour mismatch");
        }
        self.row.result = id;
        Ok(self.row)
    }
}

#[derive(Default)]
pub(in crate::native) struct Output {
    batch: Option<NavalResults>,
    sequence: u64,
}

impl Output {
    pub(in crate::native) fn observe(&mut self, mut batch: NavalResults) {
        if self.batch.is_some() {
            batch.fail("native naval result observations span multiple hours");
        }
        self.batch = Some(batch);
    }

    fn interval(&mut self, frame: &FrameInput, continuous: bool) -> Result<TableRows> {
        let batch = self.batch.take();
        if !continuous {
            return Err("native naval results first or discontinuous interval");
        }
        let mut batch = batch.ok_or("native naval result interval was not observed")?;
        if let Some(reason) = batch.failure {
            return Err(reason);
        }
        if batch.state == 0 || batch.pending() {
            return Err("incomplete native naval result observation");
        }
        // Scripted strikes can run outside the ordinary air and combat updates.
        // A result inserted or merged this hour must have an observed writer.
        let TableInput::Sampled(TableView::Complete(TableRows::NavalResults(results))) =
            &frame.tables[TableId::NavalResults.index()]
        else {
            return Err("native naval result census unavailable");
        };
        let observed = batch
            .entries
            .iter()
            .map(|row| row.result)
            .collect::<HashSet<_>>();
        if results
            .iter()
            .any(|row| row.result_hour == frame.hour && !observed.contains(&row.id))
        {
            return Err("native naval result writer outside observed interval");
        }
        let mut sequence = self.sequence;
        for entry in &mut batch.entries {
            if entry.game_hour != frame.hour {
                return Err("native naval result outside observed hour");
            }
            sequence = sequence
                .checked_add(1)
                .ok_or("native naval result sequence overflow")?;
            entry.id = sequence;
        }
        self.sequence = sequence;
        Ok(TableRows::NavalResultSources(batch.entries))
    }

    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        active: bool,
        follows: bool,
    ) {
        let index = TableId::NavalResultSources.index();
        let view = match self.interval(frame, active && follows) {
            Ok(rows) => TableView::Complete(rows),
            Err(reason) => TableView::Unavailable {
                reason: reason.into(),
            },
        };
        frame.tables[index] = TableInput::Sampled(view);
        frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
    }
}
