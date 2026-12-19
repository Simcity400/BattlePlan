use super::{Cause, Game, Removal, Result, Source, army_owner, carmy};
use engine_events::equipment_destruction;
use engine_native::equipment_entry;

pub(in crate::native::game) struct Inventory {
    pool: usize,
    entries: Vec<equipment_entry::Row>,
}

impl Inventory {
    pub(in crate::native::game) fn read(
        game: &Game,
        pointer: usize,
        offset: usize,
    ) -> Result<Self> {
        let pool = pointer
            .checked_add(offset)
            .ok_or("native equipment pool overflow")?;
        let mut entries = Vec::new();
        game.inventory(pool, |source_ordinal, variant_handle, amount_raw| {
            entries.push(equipment_entry::Row {
                source_ordinal,
                variant_handle,
                amount_raw,
                ..Default::default()
            });
        })?;
        Ok(Self { pool, entries })
    }

    pub(in crate::native::game) fn removals(
        mut self,
        game: &Game,
        record: impl FnMut(u64, i64),
    ) -> Result<()> {
        let mut after = Self::read(game, self.pool, 0)?;
        equipment_destruction::removals(&mut self.entries, &mut after.entries, record)
    }
}

#[cfg(target_arch = "x86_64")]
impl Removal {
    pub(super) fn receiver(regs: &libc::user_regs_struct, cause: Cause) -> Option<usize> {
        match cause {
            Cause::LandCombat => Some(regs.rbx as usize),
            Cause::ParadropDisruption => Some(regs.r15 as usize),
            Cause::NavalTransport => Some(regs.r13 as usize),
            _ => None,
        }
    }

    pub(super) fn combat(game: &Game, regs: &libc::user_regs_struct, cause: Cause) -> Result<Self> {
        let army = regs.rdi as usize;
        let (division, class) = game.unit(army)?;
        if class != 0 || Self::receiver(regs, cause) != Some(army) {
            return Err("native combat equipment receiver mismatch");
        }
        let measure = match cause {
            Cause::LandCombat if regs.rsi == regs.r13 && regs.rdx == 0 && regs.rcx == regs.r12 => {
                regs.rsi != 0
            }
            Cause::NavalTransport if regs.rsi == regs.r12 && regs.rdx == 1 && regs.r9 == 0 => {
                regs.rsi != 0
            }
            Cause::ParadropDisruption
                if regs.rdx == regs.rbx
                    && regs.rdx != 0
                    && regs.rbp.checked_sub(0x38) == Some(regs.rsi) =>
            {
                true
            }
            _ => return Err("native combat equipment damage arguments mismatch"),
        };
        Ok(Self {
            stack: regs.rsp,
            army,
            division,
            owner: army_owner(game, army)?,
            source: Source::Combat {
                cause,
                before: measure
                    .then(|| Inventory::read(game, army, carmy::EQUIPMENT_POOL))
                    .transpose()?,
            },
        })
    }
}
