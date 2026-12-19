use super::{
    CURRENT_GAME, Cause, Combat, DivisionEquipmentDeletionRow, Game, Loss, Output, Result,
};
use crate::native::{
    factories,
    game::{COUNTRY_PRODUCTION, Country, feed::World},
};
use engine_events::equipment_destruction::{
    army_expeditionary_owner, army_owner, fake_intel_division,
};
use engine_native::{carmy, cgame_state, cproduction_status, creference_registry, cunit};
use engine_sites::Rva;
use replay_data::rows::DivisionDeletionDisposition;
use std::collections::{BTreeMap, HashSet};

const DELETE_UNIT: Rva = Rva(0x448da90);
const COMMAND_UNIT: usize = 0x24;
const RETURN_EQUIPMENT: usize = 0x2c;
const RESETTING: usize = 0xa5a;
const RETIREMENT_QUEUE: usize = 0x4c0;

#[derive(Default)]
struct Balance {
    held: i128,
    credited: i128,
}

pub(in crate::native::game) struct Disband {
    state: usize,
    reserve: usize,
    witness: DivisionEquipmentDeletionRow,
    equipment: BTreeMap<u64, Balance>,
}

impl Disband {
    pub(in crate::native::game) fn read(
        game: &Game,
        state: usize,
        command: usize,
        name: &str,
    ) -> Option<Result<Box<Self>>> {
        if name != "CDeleteUnitCommand" {
            return None;
        }
        Self::start(game, state, command).transpose()
    }

    fn start(game: &Game, state: usize, command: usize) -> Result<Option<Box<Self>>> {
        game.check(command, DELETE_UNIT, "native disband command mismatch")?;
        let handle = game.field(command, COMMAND_UNIT)?;
        let Some(reference) = creference_registry::resolve_linux(game, &game.image, handle)? else {
            return Ok(None);
        };
        let army = reference
            .checked_sub(carmy::SECONDARY_BASE)
            .ok_or("native disband reference underflow")?;
        let requested = game.field::<u8>(command, RETURN_EQUIPMENT)? != 0;
        Self::capture(
            game,
            state,
            army,
            handle,
            Cause::DivisionDisbanded,
            requested,
        )
    }

    fn capture(
        game: &Game,
        state: usize,
        army: usize,
        handle: u64,
        cause: Cause,
        requested: bool,
    ) -> Result<Option<Box<Self>>> {
        let (id, class) = game.unit(army)?;
        if id != handle || game.field::<u8>(state, RESETTING)? != 0 {
            return Err("native division deletion target or session changed");
        }
        if class != 0 || fake_intel_division(game, army)? {
            return Ok(None);
        }
        let expeditionary_owner = army_expeditionary_owner(game, army)?;
        if cause == Cause::DivisionDisbanded && expeditionary_owner as i32 > 0 {
            return Ok(None);
        }
        let country = army_owner(game, army)?;
        let (owner, reserve) = Self::reserve(game, state, country)?;
        let refund = requested
            && game.pointer(army, cunit::NAVAL_TRANSFER_MEMBERSHIP)? == 0
            && game.division_supply_access(state, army, owner)?;
        let mut equipment = BTreeMap::<u64, Balance>::new();
        game.inventory(army + carmy::EQUIPMENT_POOL, |_, variant, amount| {
            equipment.entry(variant).or_default().held += i128::from(amount);
        })?;
        equipment.retain(|_, balance| balance.held != 0);
        let mut pending = Box::new(Self {
            state,
            reserve,
            equipment,
            witness: DivisionEquipmentDeletionRow {
                division_handle: handle,
                country,
                expeditionary_owner,
                disposition: if refund {
                    DivisionDeletionDisposition::Returned
                } else {
                    DivisionDeletionDisposition::Loss
                },
                cause: (!refund).then_some(cause),
            },
        });
        pending.reserves(game, -1)?;
        Ok(Some(pending))
    }

    fn reserve(game: &Game, state: usize, country: u32) -> Result<(Country, usize)> {
        let (identity, pointer) = World::read(game, state)?.country(country)?;
        let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let entry = links
            .element(identity.id, 4)
            .ok_or("native disband owner link missing")?;
        let owner = Country {
            pointer,
            id: identity.id,
            canonical_slot: game.field(entry, 0)?,
        };
        let status = game.pointer(pointer, COUNTRY_PRODUCTION)?;
        game.check(
            status,
            factories::PRODUCTION_STATUS,
            "native disband production status mismatch",
        )?;
        if owner.canonical_slot == 0
            || game.pointer(status, cproduction_status::COUNTRY)? != pointer
        {
            return Err("native disband reserve owner mismatch");
        }
        let reserve = status
            .checked_add(cproduction_status::STOCKPILE_POOL)
            .ok_or("native disband reserve overflow")?;
        Ok((owner, reserve))
    }

    fn reserves(&mut self, game: &Game, sign: i128) -> Result<()> {
        game.inventory(self.reserve, |_, variant, amount| {
            if let Some(balance) = self.equipment.get_mut(&variant) {
                balance.credited += sign * i128::from(amount);
            }
        })
    }

    pub(in crate::native::game) fn finish(mut self: Box<Self>, game: &Game) -> Result<Box<Self>> {
        if game.pointer(game.site(CURRENT_GAME)?, 0)? != self.state
            || game.field::<u8>(self.state, RESETTING)? != 0
            || Self::reserve(game, self.state, self.witness.country)?.1 != self.reserve
            || creference_registry::resolve_linux(game, &game.image, self.witness.division_handle)?
                .is_some()
        {
            return Err("native division retirement not confirmed");
        }
        self.reserves(game, 1)?;
        for value in self.equipment.values() {
            let expected = if self.witness.disposition == DivisionDeletionDisposition::Returned {
                value.held
            } else {
                0
            };
            if value.credited != expected {
                return Err("native division equipment return could not be verified");
            }
        }
        Ok(self)
    }
}

#[derive(Default)]
pub(super) struct Deaths {
    overruns: HashSet<u64>,
    pending: Option<Death>,
    confirmed: Vec<Disband>,
    pub(super) failure: Option<&'static str>,
}

struct Death {
    stack: u64,
    army: u64,
    queued: bool,
    deletion: Option<Box<Disband>>,
}

impl Deaths {
    pub(super) fn publish(self, output: &mut Output) {
        if let Some(reason) = self.failure {
            output.disband_failure.get_or_insert(reason);
        } else if self.pending.is_some() || !self.overruns.is_empty() {
            output
                .disband_failure
                .get_or_insert("native division retirement incomplete");
        } else {
            for deletion in self.confirmed {
                if let Err(reason) = output.record(deletion) {
                    output.disband_failure.get_or_insert(reason);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Deaths {
    fn begin(&mut self, game: &Game, regs: &libc::user_regs_struct, state: usize) -> Result<Death> {
        if self.pending.is_some() || regs.rdi as usize != state || regs.rdx != 0 {
            return Err("native combat deletion arguments mismatch");
        }
        let mut pending = Death {
            stack: regs.rsp,
            army: regs.rsi,
            queued: regs.rcx == 0,
            deletion: None,
        };
        let army = regs.rsi as usize;
        let (handle, cause) = match regs.rcx {
            1 if regs.rsi == regs.r14 => (game.unit(army)?.0, Cause::DivisionDestroyed),
            0 if regs.rsi == regs.r15 => {
                let queue = game.array(state, RETIREMENT_QUEUE, 8)?;
                let remaining =
                    u32::try_from(regs.r14 / 8).map_err(|_| "native deletion queue too long")?;
                let slot = queue
                    .count
                    .checked_sub(remaining)
                    .and_then(|index| queue.element(index, 8));
                if !regs.r14.is_multiple_of(8) || slot != Some(regs.rbx as usize) {
                    return Err("native deletion queue cursor mismatch");
                }
                let handle = game.field(regs.rbx as usize, 0)?;
                if !self.overruns.remove(&handle) {
                    return Ok(pending);
                }
                (handle, Cause::DivisionOverrun)
            }
            _ => return Err("native combat deletion receiver mismatch"),
        };
        if creference_registry::resolve_linux(game, &game.image, handle)?
            != army.checked_add(carmy::SECONDARY_BASE)
        {
            return Err("native combat deletion handle mismatch");
        }
        pending.deletion = Disband::capture(game, state, army, handle, cause, false)?;
        Ok(pending)
    }

    fn end(&mut self, game: &Game, regs: &libc::user_regs_struct) -> Result<()> {
        let pending = self
            .pending
            .take()
            .ok_or("native division deletion start missing")?;
        let army = if pending.queued { regs.r15 } else { regs.r14 };
        if regs.rsp != pending.stack || army != pending.army {
            return Err("native division deletion return mismatch");
        }
        if let Some(deletion) = pending.deletion {
            self.confirmed.push(*deletion.finish(game)?);
        }
        Ok(())
    }
}

#[cfg(target_arch = "x86_64")]
impl Combat {
    pub(in crate::native) fn overrun(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        let victim = regs.rdx as usize;
        if regs.rdx == regs.r12
            && let Ok((handle, 0)) = game.unit(victim)
            && game
                .site(CURRENT_GAME)
                .and_then(|site| game.pointer(site, 0))
                == Ok(state)
        {
            self.deletions.overruns.insert(handle);
        } else {
            self.fail_death("native overrun victim mismatch");
        }
    }

    pub(in crate::native) fn death_before(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        state: usize,
    ) {
        match self.deletions.begin(game, regs, state) {
            Ok(pending) => self.deletions.pending = Some(pending),
            Err(reason) => self.fail_death(reason),
        }
    }

    pub(in crate::native) fn death_after(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        if let Err(reason) = self.deletions.end(game, regs) {
            self.fail_death(reason);
        }
    }
}

impl Output {
    pub(in crate::native::game) fn disband(&mut self, result: Result<Box<Disband>>) {
        if let Err(reason) = result.and_then(|disband| self.record(*disband)) {
            self.disband_failure.get_or_insert(reason);
        }
    }

    fn record(&mut self, disband: Disband) -> Result<()> {
        let witness = disband.witness;
        let Err(index) = self
            .disbands
            .binary_search_by_key(&witness.division_handle, |row| row.division_handle)
        else {
            return Err("native division deleted twice in one interval");
        };
        if let Some(cause) = witness.cause {
            for (variant, balance) in disband.equipment {
                let amount =
                    i64::try_from(balance.held).map_err(|_| "native disband total overflow")?;
                self.disband_losses
                    .push(Loss::removal(witness.country, cause, variant, amount));
            }
        }
        self.disbands.insert(index, witness);
        Ok(())
    }
}
