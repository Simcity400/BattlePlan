use super::{Result, Snapshot, TableId, TableRows};
use replay_data::rows::OperationCompletionRow;

#[derive(Default)]
pub(in crate::native) struct Batch {
    hour: Option<i32>,
    rows: Vec<OperationCompletionRow>,
    failure: Option<&'static str>,
}

impl Batch {
    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    fn finish(mut self, hour: i32, sequence: &mut u64) -> Result<TableRows> {
        if let Some(reason) = self.failure {
            return Err(reason);
        }
        if self.hour != Some(hour) {
            return Err("native operation completion pass does not match the recorded hour");
        }
        let mut next = *sequence;
        for row in &mut self.rows {
            if row.completion_hour != hour {
                return Err("native operation completion belongs to another hour");
            }
            next = next
                .checked_add(1)
                .ok_or("native operation completion sequence overflow")?;
            row.sequence = next;
        }
        *sequence = next;
        self.rows
            .sort_unstable_by_key(|row| (row.owner, row.sequence));
        Ok(TableRows::OperationCompletions(self.rows))
    }
}

#[cfg(target_arch = "x86_64")]
impl Batch {
    pub(in crate::native) fn new(hour: i32) -> Self {
        Self {
            hour: Some(hour),
            ..Self::default()
        }
    }

    pub(in crate::native) fn hit(&mut self, game: &super::Game, regs: &libc::user_regs_struct) {
        if regs.rax as u8 == 0 || self.failure.is_some() {
            return;
        }
        match Self::read(game, regs) {
            Ok(row) => self.rows.push(row),
            Err(reason) => self.fail(reason),
        }
    }

    fn read(game: &super::Game, regs: &libc::user_regs_struct) -> Result<OperationCompletionRow> {
        use super::{Block, OPERATION};
        use crate::native::game::{COUNTRY, CURRENT_DATE, CURRENT_GAME};
        use engine_native::{ccountry, coperation_instance as instance};

        const INSTANCE_LOCAL: usize = 0x30;
        let slot = (regs.rbp as usize)
            .checked_sub(INSTANCE_LOCAL)
            .ok_or("invalid native operation completion frame")?;
        let pointer = game.pointer(slot, 0)?;
        let id = game.reference(pointer, OPERATION, instance::REFERENCE_TYPE)?;
        if id == 0 {
            return Err("null native operation completion handle");
        }
        let body = Block::<{ instance::DETECTED + 1 }>::read(game, pointer)?;
        let owner = ccountry::identity(
            game,
            body.pointer(instance::OWNER_COUNTRY)?,
            game.site(COUNTRY)?,
        )?;
        if owner == 0 {
            return Err("null native operation completion owner");
        }
        let terminal = body.field::<u8>(instance::TERMINAL)?;
        let bonus = body.field::<u8>(instance::BONUS)?;
        let detected = body.field::<u8>(instance::DETECTED)?;
        if terminal != 1 || bonus > 1 || detected > 1 {
            return Err("invalid native operation completion flags");
        }
        let effect_description = body.text(game, pointer, instance::EFFECT_DESCRIPTION)?;
        let state = game.pointer(game.site(CURRENT_GAME)?, 0)?;
        Ok(OperationCompletionRow {
            owner,
            sequence: 0,
            id,
            target: body.field(instance::TARGET_COUNTRY_ID)?,
            definition_token: game.operation_definition(body.pointer(instance::DEFINITION)?)?,
            completion_hour: game.field(state, CURRENT_DATE + 8)?,
            terminal,
            bonus,
            detected,
            description_required: effect_description.len() as u64,
            description_error: 0,
            effect_description,
        })
    }
}

#[derive(Default)]
pub(in crate::native) struct Output {
    received: Option<Batch>,
}

impl Output {
    pub(in crate::native) fn observe(&mut self, mut batch: Batch) {
        if self.received.is_some() {
            batch.fail("multiple native operation passes before one snapshot");
        }
        self.received = Some(batch);
    }

    pub(in crate::native) fn interrupt(&mut self) {
        self.received
            .get_or_insert_default()
            .fail("native operation completion observation interrupted");
    }

    pub(in crate::native) fn assemble(
        &mut self,
        snapshot: &mut Snapshot,
        hour: i32,
        continuous: bool,
        sequence: &mut u64,
    ) {
        let batch = self.received.take();
        let result = if continuous {
            batch
                .ok_or("native operation completion pass was not observed")
                .and_then(|batch| batch.finish(hour, sequence))
        } else {
            Err("operation completions were not followed in the game without a break")
        };
        snapshot.record(TableId::OperationCompletions, result);
    }
}
