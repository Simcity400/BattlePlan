mod air;
mod combat;
mod disband;
mod garrison;
pub(super) use air::WingInventory;
pub(super) use combat::Inventory;
pub(super) use disband::Disband;

use super::{CURRENT_GAME, Game, Result};
use engine_events::equipment_destruction::army_owner;
use engine_native::{carmy, equipment_entry::FIXED_POINT_SCALE};
use replay_data::rows::{
    DivisionEquipmentDeletionRow, DivisionStatusRow, EQUIPMENT_DESTRUCTION_PARTIAL_REASON,
    EquipmentDestructionCause as Cause, EquipmentDestructionCoverage as Coverage,
    EquipmentDestructionRow as Loss, NuclearStrikePart, Recorded, TableId, TableRows,
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};

pub(in crate::native) type Batch = Measurements<Removal>;

pub(in crate::native) struct Measurements<T> {
    pending: Option<T>,
    losses: Vec<Loss>,
    failure: Option<&'static str>,
}

impl<T> Default for Measurements<T> {
    fn default() -> Self {
        Self {
            pending: None,
            losses: Vec::new(),
            failure: None,
        }
    }
}

#[derive(Default)]
pub(in crate::native) struct Combat {
    army: Batch,
    air: Measurements<air::Removal>,
    garrison: Measurements<garrison::Removal>,
    deletions: disband::Deaths,
}

impl Combat {
    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.army.fail(reason);
    }

    pub(in crate::native) fn fail_air(&mut self, reason: &'static str) {
        self.air.fail(reason);
    }

    pub(in crate::native) fn fail_garrison(&mut self, reason: &'static str) {
        self.garrison.fail(reason);
    }

    pub(in crate::native) fn fail_death(&mut self, reason: &'static str) {
        self.deletions.failure.get_or_insert(reason);
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before_combat(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        self.army
            .begin(|| Removal::combat(game, regs, Cause::LandCombat));
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before_paradrop(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
    ) {
        self.army
            .begin(|| Removal::combat(game, regs, Cause::ParadropDisruption));
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before_transport(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
    ) {
        self.army
            .begin(|| Removal::combat(game, regs, Cause::NavalTransport));
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        self.army.after(game, regs);
    }
}

enum Source {
    Attrition {
        pointer: usize,
        variant: u64,
        before: i64,
    },
    Combat {
        cause: Cause,
        before: Option<Inventory>,
    },
}

pub(in crate::native) struct Removal {
    stack: u64,
    army: usize,
    division: u64,
    owner: u32,
    source: Source,
}

#[cfg(target_arch = "x86_64")]
impl Removal {
    fn quantity(game: &Game, pool: usize, pointer: usize) -> Result<i64> {
        use super::equipment::{EQUIPMENT_POOL, visit_entries};
        use engine_events::equipment_destruction::add_variant_quantity;
        use engine_native::{cequipment_variant::pool::ITEMS, equipment_entry::STRIDE};

        game.check(pool, EQUIPMENT_POOL, "native attrition pool type mismatch")?;
        let entries = game.array(pool, ITEMS, STRIDE)?;
        let mut total = 0;
        visit_entries::<STRIDE>(game, entries, |_, entry| {
            total = add_variant_quantity(total, pointer, &entry.0)?;
            Ok(())
        })?;
        if game.array(pool, ITEMS, STRIDE)? != entries {
            return Err("destruction pool changed during variant read");
        }
        Ok(total)
    }

    fn attrition(game: &Game, regs: &libc::user_regs_struct, state: usize) -> Result<Self> {
        let army = regs.r13 as usize;
        let pool = regs.rdi as usize;
        let (division, class) = game.unit(army)?;
        if class != 0
            || army.checked_add(carmy::EQUIPMENT_POOL) != Some(pool)
            || regs.rsi != regs.rbx
            || regs.r15 == 0
            || regs.r15.checked_mul(FIXED_POINT_SCALE as u64) != Some(regs.rdx)
            || game.pointer(game.site(CURRENT_GAME)?, 0)? != state
        {
            return Err("native attrition removal arguments mismatch");
        }
        let pointer = regs.rsi as usize;
        Ok(Self {
            stack: regs.rsp,
            army,
            division,
            owner: army_owner(game, army)?,
            source: Source::Attrition {
                pointer,
                variant: game.variant(pointer)?,
                before: Self::quantity(game, pool, pointer)?,
            },
        })
    }

    fn finish(
        self,
        game: &Game,
        regs: &libc::user_regs_struct,
        losses: &mut Vec<Loss>,
    ) -> Result<()> {
        if regs.rsp != self.stack
            || game.unit(self.army)? != (self.division, 0)
            || army_owner(game, self.army)? != self.owner
        {
            return Err("native division changed during equipment removal");
        }
        match self.source {
            Source::Attrition {
                pointer,
                variant,
                before,
            } => {
                if regs.r13 as usize != self.army
                    || regs.rbx as usize != pointer
                    || game.variant(pointer)? != variant
                {
                    return Err("native attrition removal operands changed");
                }
                let after = Self::quantity(game, self.army + carmy::EQUIPMENT_POOL, pointer)?;
                let amount = before
                    .checked_sub(after)
                    .ok_or("destruction difference overflow")?;
                if amount != 0 {
                    losses.push(Loss::removal(self.owner, Cause::Attrition, variant, amount));
                }
            }
            Source::Combat { cause, before } => {
                if Self::receiver(regs, cause) != Some(self.army) {
                    return Err("native combat equipment receiver changed");
                }
                if let Some(before) = before {
                    before.removals(game, |variant, amount| {
                        losses.push(Loss::removal(self.owner, cause, variant, amount));
                    })?;
                }
            }
        }
        Ok(())
    }
}

impl<T> Measurements<T> {
    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    #[cfg(target_arch = "x86_64")]
    fn begin(&mut self, read: impl FnOnce() -> Result<T>) {
        if self.pending.is_some() {
            self.fail("nested native equipment removal");
        }
        if self.failure.is_none() {
            match read() {
                Ok(removal) => self.pending = Some(removal),
                Err(reason) => self.fail(reason),
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    fn end(&mut self, record: impl FnOnce(T, &mut Vec<Loss>) -> Result<()>) {
        if self.failure.is_some() {
            return;
        }
        let Some(removal) = self.pending.take() else {
            self.fail("native equipment removal start missing");
            return;
        };
        if let Err(reason) = record(removal, &mut self.losses) {
            self.fail(reason);
        }
    }

    fn finish(self) -> Result<Vec<Loss>> {
        if let Some(reason) = self.failure {
            return Err(reason);
        }
        if self.pending.is_some() {
            return Err("native equipment removal did not finish");
        }
        Ok(self.losses)
    }
}

impl Batch {
    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn before(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        self.begin(|| Removal::attrition(game, regs, state));
    }

    #[cfg(target_arch = "x86_64")]
    pub(in crate::native) fn after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        self.end(|removal, losses| removal.finish(game, regs, losses));
    }

    fn rows(
        self,
        frame: &FrameInput,
        disbanded: Vec<Loss>,
        combat: Option<Combat>,
    ) -> Result<Vec<Loss>> {
        let mut losses = self.finish()?;
        losses.extend(disbanded);
        let mut reason = String::from(
            "Native equipment losses are partial. Some scripted effects and transfers are unobserved.",
        );
        if let Some(combat) = combat {
            for (source, measured) in [
                ("Army", combat.army.finish()),
                ("Aircraft", combat.air.finish()),
                ("Garrison", combat.garrison.finish()),
            ] {
                match measured {
                    Ok(removed) => losses.extend(removed),
                    Err(error) => {
                        reason.push_str(&format!(" {source} losses unavailable ({error})."));
                    }
                }
            }
        } else {
            reason.push_str(" Combat loss observation was interrupted.");
        }
        if let Some(TableRows::NuclearStrikes(strikes)) =
            frame.sampled_rows(TableId::NuclearStrikes)
        {
            for strike in strikes {
                if strike.complete(NuclearStrikePart::Equipment) {
                    for loss in &strike.equipment {
                        let cause = if loss.wing {
                            Cause::AirNuclear
                        } else {
                            Cause::Immediate
                        };
                        losses.push(Loss::removal(
                            loss.country,
                            cause,
                            loss.variant,
                            loss.amount_raw,
                        ));
                    }
                }
            }
        }
        let mut rows = Loss::aggregate(losses)?;
        Loss::mark_incomplete(&mut rows, Coverage::SupplementalUnavailable, &reason)?;
        Ok(rows)
    }
}

fn no_transfers(frame: &FrameInput) -> bool {
    matches!(frame.sampled_rows(TableId::SentVolunteers), Some(TableRows::SentVolunteers(rows)) if rows.is_empty())
        && matches!(frame.sampled_rows(TableId::VolunteerHosts), Some(TableRows::VolunteerHosts(rows)) if rows.is_empty())
        && matches!(frame.sampled_rows(TableId::CountryStabilityInputs), Some(TableRows::CountryStabilityInputs(rows))
            if rows.iter().all(|row| row.exile_host == Recorded::Value(Some(0))))
        && matches!(frame.sampled_rows(TableId::Capitulation), Some(TableRows::Capitulation(rows))
            if rows.iter().all(|row| row.capitulated == 0 && row.capitulated_hour < frame.hour))
        && matches!(frame.sampled_rows(TableId::DivisionStatus), Some(TableRows::DivisionStatus(rows))
            if rows.iter().all(|row| row.move_flags & DivisionStatusRow::MOVE_EXILED == 0))
}

#[derive(Default)]
pub(in crate::native) struct Output {
    batch: Option<Batch>,
    combat: Option<Combat>,
    previously_clear: bool,
    disbands: Vec<DivisionEquipmentDeletionRow>,
    disband_losses: Vec<Loss>,
    disband_failure: Option<&'static str>,
}

impl Output {
    pub(in crate::native) fn observe(&mut self, mut batch: Batch) {
        if self.batch.is_some() {
            batch.fail("multiple native attrition passes in one hour");
        }
        self.batch = Some(batch);
    }

    pub(in crate::native) fn combat(&mut self, mut batch: Combat) {
        if self.combat.is_some() {
            let reason = "multiple native combat passes in one hour";
            batch.fail(reason);
            batch.fail_air(reason);
            batch.fail_garrison(reason);
            batch.fail_death(reason);
        }
        std::mem::take(&mut batch.deletions).publish(self);
        self.combat = Some(batch);
    }

    pub(in crate::native) fn interrupt(&mut self) {
        self.batch
            .get_or_insert_default()
            .fail("native attrition pass interrupted");
        self.previously_clear = false;
        self.disband_failure = Some("native disband observation interrupted");
    }

    pub(in crate::native) fn disbands(&self) -> &[DivisionEquipmentDeletionRow] {
        &self.disbands
    }

    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        active: bool,
        follows: bool,
        accounted: bool,
    ) {
        let clear = active && no_transfers(frame);
        let disbands = std::mem::take(&mut self.disbands);
        let mut disband_losses = std::mem::take(&mut self.disband_losses);
        let failure = self.disband_failure.take();
        if !accounted || failure.is_some() {
            disband_losses.clear();
        }
        let deletions = if !follows {
            Err(EQUIPMENT_DESTRUCTION_PARTIAL_REASON)
        } else if let Some(reason) = failure {
            Err(reason)
        } else if accounted && self.previously_clear && clear {
            Ok(TableRows::DivisionEquipmentDeletions(disbands))
        } else {
            Err("native division deletion or transfer could not be verified")
        };
        self.previously_clear = clear;
        let batch = self.batch.take();
        let combat = self.combat.take();
        let losses = if !follows {
            let mut rows = Vec::new();
            Loss::mark_incomplete(
                &mut rows,
                Coverage::PartialInterval,
                EQUIPMENT_DESTRUCTION_PARTIAL_REASON,
            )
            .map(|()| rows)
        } else {
            batch
                .filter(|_| active)
                .ok_or("native attrition pass unavailable")
                .and_then(|batch| batch.rows(frame, disband_losses, combat))
        };
        for (id, result) in [
            (
                TableId::EquipmentDestruction,
                losses.map(TableRows::EquipmentDestruction),
            ),
            (TableId::DivisionEquipmentDeletions, deletions),
        ] {
            frame.tables[id.index()] = TableInput::Sampled(match result {
                Ok(rows) => TableView::Complete(rows),
                Err(reason) => TableView::Unavailable {
                    reason: reason.into(),
                },
            });
            frame.metrics.table_ns[id.index()] = READ_TIME_NOT_RECORDED;
        }
    }
}
