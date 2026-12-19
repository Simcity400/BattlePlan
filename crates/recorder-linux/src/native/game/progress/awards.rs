use super::{Block, COUNTRY_FUEL, Country, FUEL, Game, Result, TableId};
use crate::native::game::{COUNTRY, CURRENT_GAME, air, naval};
use collector_fuel_awards::{
    fuel_awards::Entry,
    tables::{Captured, Windows},
};
use engine_fuel::{
    ccountry_fuel_status as status,
    fuel_awards::{Recipient, Started, settle_verified, start_verified},
};
use engine_native::{ccountry, cgame_state, creference_registry, cunit};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::{cair_base_layout as base, ccountry_air_container as container};
use engine_sites::{
    Rva,
    linux::{FUEL_BEGIN, FUEL_DISTRIBUTE, FUEL_ENTER, FUEL_EXIT, FUEL_SETTLED},
};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};
use std::io;

const INITIALIZE_HISTORY: usize = 0xd0;

#[derive(Default)]
pub(in crate::native) struct FuelBatch {
    pending: Option<Distribution>,
    entries: Vec<Entry>,
    names: Vec<u8>,
    failure: Option<&'static str>,
    finished: bool,
}

struct Distribution {
    country: Country,
    links: Array,
    status: usize,
    started: Option<Started>,
    priority: i32,
    refused: bool,
}

#[cfg(target_arch = "x86_64")]
impl FuelBatch {
    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    pub(in crate::native) fn hit(&mut self, game: &Game, regs: &libc::user_regs_struct, site: Rva) {
        if self.failure.is_none()
            && let Err(reason) = self.capture(game, regs, site)
        {
            self.fail(reason);
        }
    }

    fn capture(&mut self, game: &Game, regs: &libc::user_regs_struct, site: Rva) -> Result<()> {
        match site {
            FUEL_ENTER if self.pending.is_none() => {
                let distribution = Distribution::enter(game, regs)?;
                if game.field::<u8>(distribution.status, INITIALIZE_HISTORY)? != 0 {
                    self.entries.push(Entry {
                        country: distribution.country.id,
                        started: Started {
                            status: distribution.status,
                            ..Default::default()
                        },
                        reset: true,
                        ..Default::default()
                    });
                }
                self.pending = Some(distribution);
            }
            FUEL_EXIT if self.pending.is_none() => self.finished = true,
            FUEL_BEGIN => {
                let pending = self.pending.as_mut().ok_or("native fuel country absent")?;
                pending.started = Some(pending.read(game, regs.rbx as usize)?);
            }
            FUEL_DISTRIBUTE => {
                let pending = self.pending.as_mut().ok_or("native fuel country absent")?;
                if !pending.refused
                    && let Err(reason) =
                        pending.distribute(game, regs, &mut self.entries, &mut self.names)
                {
                    // One unreadable recipient breaks only its supplying country's window.
                    pending.refused = true;
                    eprintln!(
                        "Native fuel recipients for {} unavailable: {reason}",
                        pending.country.id
                    );
                }
            }
            FUEL_SETTLED => {
                let pending = self.pending.take().ok_or("native fuel country absent")?;
                let started = pending.started.ok_or("native fuel start absent")?;
                let now = pending.read(game, regs.rbx as usize)?;
                let settled = settle_verified(game, started, now)?;
                self.entries.push(Entry {
                    root: pending.status as u64,
                    country: pending.country.id,
                    started,
                    settled,
                    refused: pending.refused,
                    ..Default::default()
                });
            }
            _ => return Err("unexpected native fuel stage"),
        }
        Ok(())
    }
}

#[cfg(target_arch = "x86_64")]
impl Distribution {
    fn enter(game: &Game, regs: &libc::user_regs_struct) -> Result<Self> {
        let state = regs.r13 as usize;
        let pointer = regs.rdi as usize;
        game.check(pointer, COUNTRY, "invalid native fuel country")?;
        let id = game.field(pointer, ccountry::ID)?;
        let links = game.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let canonical_slot = slot(game, links, id)?;
        let countries = game.array(state, cgame_state::COUNTRIES, 8)?;
        let address = countries
            .element(canonical_slot, 8)
            .ok_or("native fuel country outside roster")?;
        if game.pointer(game.site(CURRENT_GAME)?, 0)? != state
            || canonical_slot == 0
            || u64::from(canonical_slot) != regs.r15
            || game.pointer(address, 0)? != pointer
        {
            return Err("native fuel country identity mismatch");
        }
        let status = game.pointer(pointer, COUNTRY_FUEL)?;
        game.check(status, FUEL, "invalid native fuel status")?;
        if game.pointer(status, status::COUNTRY)? != pointer {
            return Err("native fuel status backlink mismatch");
        }
        Ok(Self {
            country: Country {
                pointer,
                canonical_slot,
                id,
            },
            links,
            status,
            started: None,
            priority: 3,
            refused: false,
        })
    }

    fn read(&self, game: &Game, status: usize) -> Result<Started> {
        if status != self.status {
            return Err("native fuel status changed during distribution");
        }
        let instance = game.field(self.country.pointer, ccountry::SURRENDER_TARGET)?;
        start_verified(game, status, self.country.id, instance)
    }

    fn distribute(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        entries: &mut Vec<Entry>,
        names: &mut Vec<u8>,
    ) -> Result<()> {
        // The three vectors hold (recipient, requested fuel) pairs. The game
        // walks them in order, sharing R12's rounding phase across all three.
        const FRAME: usize = 0xa0;
        let address = (regs.rbp as usize)
            .checked_sub(FRAME)
            .ok_or("invalid native fuel distribution frame")?;
        let frame = Block::<FRAME>::read(game, address)?;
        let priority = frame.field::<i32>(FRAME - 0x84)?;
        let started = self
            .started
            .ok_or("native fuel distribution missing start")?;
        let mut phase = regs.r12 as u32;
        let ratio = regs.r8 as i64;
        if frame.pointer(FRAME - 0x30)? != self.status
            || !(0..self.priority).contains(&priority)
            || phase != started.history_index.wrapping_add(started.remaining_hours) as u32
            || ratio <= 0
        {
            return Err("native fuel priority operands mismatch");
        }
        self.priority = priority;
        let groups = [
            (
                frame.pointer(FRAME - 0x48)?,
                frame.field::<i32>(FRAME - 0x80)?,
            ),
            (frame.pointer(FRAME - 0xa0)?, frame.field(FRAME - 0x94)?),
            (regs.r15 as usize, frame.field(FRAME - 0x34)?),
        ];
        for (kind, (data, count)) in groups.into_iter().enumerate() {
            let count = u32::try_from(count).map_err(|_| "invalid native fuel recipient count")?;
            let pairs = Array { data, count };
            for index in 0..count {
                let address = pairs.element(index, 16).ok_or("invalid native fuel pair")?;
                let pair = Block::<16>::read(game, address)?;
                let pointer = pair.pointer(0)?;
                let requested = pair.field::<i64>(8)?;
                let mut factor = ratio;
                if ratio < status::MODIFIER_SCALE {
                    phase = phase.wrapping_add(1);
                    if phase & 1 == 0 {
                        factor += 100;
                    }
                }
                let amount = requested.wrapping_mul(factor) / status::MODIFIER_SCALE;
                let recipient = self.recipient(game, pointer, kind as u32)?;
                let mut entry = Entry {
                    root: self.status as u64,
                    country: self.country.id,
                    recipient: Some(recipient),
                    amount,
                    ..Default::default()
                };
                let stored = match kind {
                    0 => Some(game.fuel_division_name(pointer)),
                    2 => Some(game.text(pointer + naval::TASK_FORCE_NAME)),
                    _ => None,
                };
                match stored {
                    Some(Ok(name)) => {
                        entry.name = Some((names.len(), name.len()));
                        names.extend_from_slice(&name);
                    }
                    Some(Err(reason)) => entry.name_reason = Some(reason),
                    None => {}
                }
                entries.push(entry);
            }
        }
        Ok(())
    }

    fn recipient(&self, game: &Game, pointer: usize, kind: u32) -> Result<Recipient> {
        let (reference, owner, host) = if kind == 1 {
            let reference = game.reference(pointer, air::AIR_BASE, base::TYPE)?;
            if creference_registry::resolve_linux(game, &game.image, reference)? != Some(pointer) {
                return Err("native fuel air base registry identity mismatch");
            }
            let containers = game.array(pointer, base::COUNTRY_CONTAINERS, 8)?;
            let address = containers
                .element(self.country.canonical_slot, 8)
                .ok_or("native fuel air container outside roster")?;
            let container = game.pointer(address, 0)?;
            game.check(
                container,
                air::score::AIR_CONTAINER,
                "invalid native fuel air container",
            )?;
            let owner = game.field(container, container::COUNTRY)?;
            if slot(game, self.links, owner)? != self.country.canonical_slot {
                return Err("native fuel air container owner mismatch");
            }
            (reference, owner, game.field(pointer, base::HOST_REFERENCE)?)
        } else {
            let reference = game.fuel_unit(pointer, u32::from(kind == 2))?;
            (reference, game.field(pointer, cunit::ROSTER_OWNER)?, 0)
        };
        Ok(Recipient {
            kind,
            reference,
            owner,
            host,
        })
    }
}

fn slot(game: &Game, links: Array, owner: u32) -> Result<u32> {
    let address = links
        .element(owner, 4)
        .ok_or("native fuel country link absent")?;
    game.field(address, 0)
}

#[derive(Default)]
pub(in crate::native) struct Output {
    batch: Option<FuelBatch>,
    windows: Windows,
    cursor: u64,
}

impl Output {
    pub(in crate::native) fn observe(&mut self, mut batch: FuelBatch) {
        if self.batch.is_some() {
            batch.failure = Some("multiple native fuel passes before the next sample");
        }
        self.batch = Some(batch);
    }

    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        active: bool,
        follows: bool,
    ) -> io::Result<()> {
        let batch = self.batch.take().unwrap_or_default();
        let failure = if !active {
            Some("native fuel observation inactive")
        } else if !follows {
            None
        } else {
            batch
                .failure
                .or_else(|| (!batch.finished).then_some("native fuel pass incomplete"))
        };
        let captured = match failure {
            Some(reason) => {
                let mut captured = Captured::vacant();
                captured.fail(reason);
                captured
            }
            None => Captured::from_entries(&mut self.cursor, batch.entries, batch.names)?,
        };
        // CountryFuel is sampled daily. Advance the same 24-hour window as the
        // Windows collector even on hours when the census is skipped.
        self.windows
            .assemble(frame.branch, frame.hour, &captured, &mut frame.tables)?;
        let index = TableId::FuelAwardRecipients.index();
        if let Some(reason) = failure
            && matches!(
                frame.tables[index],
                TableInput::Sampled(TableView::Complete(_))
            )
        {
            frame.tables[index] = TableInput::Sampled(TableView::Unavailable {
                reason: reason.into(),
            });
        }
        frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
        Ok(())
    }
}
