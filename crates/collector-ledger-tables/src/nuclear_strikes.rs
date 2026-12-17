use crate::{
    clock::qpc,
    table_capture::{CaptureRows, grow_vec},
    table_conversion::unavailable,
};
use collector_observers::nuclear_strikes::{self as producer, Entry, Item, Phase};
use engine_allocation as allocation;
use engine_events::{event_feed_sites::CountryIdentity, nuclear_strike_sites::Unit};
use engine_native_memory::{Memory, walk::Outcome};
use replay_data::{
    rows::NuclearBuildingDamage, rows::NuclearEquipmentLoss, rows::NuclearStrikePart,
    rows::NuclearStrikeRefusal, rows::NuclearStrikeRow, rows::NuclearUnitDamage,
    rows::NuclearWarSupport, rows::NuclearWingLoss, rows::TableId, rows::TableRows,
};
use replay_frame::frame::{TableInput, TableView};
use std::sync::atomic::{AtomicBool, Ordering};

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::NuclearStrikes];
pub type Capacities = usize;
pub struct Captured {
    rows: CaptureRows<Entry>,
    loss_recorded: AtomicBool,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&0)
    }
    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(*c),
            loss_recorded: AtomicBool::new(false),
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
        self.loss_recorded.store(false, Ordering::Relaxed);
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        *c = (*c).max(producer::capacity());
        grow_vec(&mut self.rows.rows, *c);
    }
    pub fn fail(&mut self, reason: &'static str) {
        self.rows.fail(Outcome::Unavailable { reason });
        self.loss_recorded.store(false, Ordering::Relaxed);
    }
    /// # Safety
    /// Caller must hold hourly capture admission as the sole consumer of nuclear-strike events
    /// while observer storage stays live and teardown is excluded.
    pub unsafe fn capture(
        &mut self,
        _memory: &impl Memory,
        _base: usize,
        _state: usize,
    ) -> [u64; N] {
        self.reset();
        let started = qpc();
        // SAFETY: Caller holds hourly capture admission as the sole nuclear-strikes consumer.
        self.rows.outcome = match unsafe { producer::drain(&mut self.rows.rows) } {
            Ok(len) => Outcome::Rows { len },
            Err(reason) => Outcome::Unavailable { reason },
        };
        [qpc().saturating_sub(started).max(0) as u64]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }
    fn project_tables(&self, record_loss: bool) -> [TableView; N] {
        let Outcome::Rows { len } = self.rows.outcome else {
            return [unavailable(match self.rows.outcome {
                Outcome::Unavailable { reason } => reason,
                _ => "nuclear strike incomplete drain",
            })];
        };
        match project(&self.rows.rows[..len]) {
            Ok(rows) => [TableView::Complete(TableRows::NuclearStrikes(rows))],
            Err(reason) => {
                if record_loss && !self.loss_recorded.swap(true, Ordering::AcqRel) {
                    // SAFETY: Caller is the owning publication path recording loss once.
                    unsafe { producer::lost_output(len) };
                }
                [unavailable(reason)]
            }
        }
    }
    pub fn tables(&self) -> [TableView; N] {
        self.project_tables(false)
    }
    /// # Safety
    /// Caller must be the owning spool publication path converting this frame while observer
    /// storage stays live; conversion failure records `lost_output` at most once per frame.
    pub unsafe fn table_inputs(&self) -> [TableInput; N] {
        self.project_tables(true).map(TableInput::Sampled)
    }
}

fn push<T>(values: &mut Vec<T>, value: T) -> Result<(), &'static str> {
    allocation::reserve(values, 1).map_err(|_| "collector allocation failed")?;
    values.push(value);
    Ok(())
}

fn country(identity: CountryIdentity) -> replay_data::event_feed_rows::EventFeedCountry {
    replay_data::event_feed_rows::EventFeedCountry {
        reference: identity.reference,
        id: identity.id,
        instance: identity.instance,
    }
}

const UNPAIRED: &[u8] = b"nuclear strike unit after read missing";
const DIFFERS: &[u8] = b"nuclear strike unit read before and after differ";

fn damage(before: &Unit, after: &Unit) -> Option<NuclearUnitDamage> {
    (before.class == after.class).then_some(NuclearUnitDamage {
        handle: before.handle,
        class: before.class,
        owner: before.owner,
        strength_before: before.strength,
        strength_after: after.strength,
        organisation_before: before.organisation,
        organisation_after: after.organisation,
        manpower_before: before.manpower,
        manpower_after: after.manpower,
    })
}

struct Before {
    unit: Unit,
    position: usize,
    paired: bool,
}

struct Assembly {
    row: NuclearStrikeRow,
    call: Option<u32>,
    before: Vec<Before>,
    sorted: bool,
}
impl Assembly {
    fn refuse(
        &mut self,
        part: NuclearStrikePart,
        reason: &[u8],
        count: u32,
    ) -> Result<(), &'static str> {
        match self
            .row
            .refusals
            .iter_mut()
            .find(|refusal| refusal.part == part && refusal.reason == reason)
        {
            Some(refusal) => {
                refusal.count = refusal
                    .count
                    .checked_add(count)
                    .ok_or("nuclear strike refusal count overflow")?;
            }
            None => push(
                &mut self.row.refusals,
                NuclearStrikeRefusal {
                    part,
                    reason: allocation::copy_vec(reason)
                        .map_err(|_| "collector allocation failed")?,
                    count,
                },
            )?,
        }
        Ok(())
    }
    fn enter(&mut self, call: Option<u32>) -> Result<(), &'static str> {
        if self.call == call {
            return Ok(());
        }
        let unpaired = self.before.iter().filter(|before| !before.paired).count();
        if unpaired != 0 {
            let unpaired =
                u32::try_from(unpaired).map_err(|_| "nuclear strike refusal count overflow")?;
            self.refuse(NuclearStrikePart::Units, UNPAIRED, unpaired)?;
        }
        self.before.clear();
        self.sorted = false;
        self.call = call;
        Ok(())
    }
    fn push_before(&mut self, call: u32, unit: Unit) -> Result<(), &'static str> {
        self.enter(Some(call))?;
        let position = self.before.len();
        self.sorted = false;
        push(
            &mut self.before,
            Before {
                unit,
                position,
                paired: false,
            },
        )
    }
    fn pair_after(&mut self, call: u32, unit: Unit) -> Result<(), &'static str> {
        self.enter(Some(call))?;
        if !self.sorted {
            self.before
                .sort_unstable_by_key(|before| (before.unit.handle, before.position));
            self.sorted = true;
        }
        let first = self
            .before
            .partition_point(|before| before.unit.handle < unit.handle);
        let Some(before) = self.before[first..]
            .iter_mut()
            .take_while(|before| before.unit.handle == unit.handle)
            .find(|before| !before.paired)
        else {
            return Ok(());
        };
        before.paired = true;
        let damaged = damage(&before.unit, &unit);
        match damaged {
            Some(damaged) => push(&mut self.row.units, damaged),
            None => self.refuse(NuclearStrikePart::Units, DIFFERS, 1),
        }
    }
    fn finish(mut self) -> Result<NuclearStrikeRow, &'static str> {
        self.enter(None)?;
        let equipment = &mut self.row.equipment;
        equipment.sort_unstable_by_key(|loss| (loss.country, loss.wing, loss.variant));
        let mut merged: Vec<NuclearEquipmentLoss> =
            allocation::vec(equipment.len()).map_err(|_| "collector allocation failed")?;
        for loss in equipment.drain(..) {
            match merged.last_mut() {
                Some(last)
                    if (last.country, last.wing, last.variant)
                        == (loss.country, loss.wing, loss.variant) =>
                {
                    last.amount_raw = last
                        .amount_raw
                        .checked_add(loss.amount_raw)
                        .ok_or("nuclear strike equipment sum overflow")?;
                }
                _ => merged.push(loss),
            }
        }
        merged.retain(|loss| loss.amount_raw != 0);
        self.row.equipment = merged;
        Ok(self.row)
    }
}

fn project(entries: &[Entry]) -> Result<Vec<NuclearStrikeRow>, &'static str> {
    let mut rows = Vec::new();
    let mut current: Option<Assembly> = None;
    for entry in entries {
        if let Item::Strike { hour, strike } = entry.item {
            if let Some(done) = current.take() {
                push(&mut rows, done.finish()?)?;
            }
            current = Some(Assembly {
                row: NuclearStrikeRow {
                    id: entry.id,
                    hour,
                    launcher: country(strike.launcher),
                    nuke_type: strike.nuke_type,
                    province: strike.province,
                    state: strike.state,
                    owner: country(strike.owner),
                    controller: strike.controller,
                    ..Default::default()
                },
                call: None,
                before: Vec::new(),
                sorted: false,
            });
            continue;
        }
        let strike = current
            .as_mut()
            .ok_or("nuclear strike outcome precedes its strike")?;
        match entry.item {
            Item::Strike { .. } => unreachable!("handled above"),
            Item::WarSupport {
                country,
                before,
                after,
            } => push(
                &mut strike.row.war_support,
                NuclearWarSupport {
                    country,
                    before_raw: before,
                    after_raw: after,
                },
            )?,
            Item::Building {
                state,
                province,
                controller,
                building_type,
                amount_raw,
            } => push(
                &mut strike.row.buildings,
                NuclearBuildingDamage {
                    state,
                    province,
                    controller,
                    building_type,
                    amount_raw,
                },
            )?,
            Item::Unit {
                phase: Phase::Before,
                call,
                unit,
            } => strike.push_before(call, unit)?,
            Item::Unit {
                phase: Phase::After,
                call,
                unit,
            } => strike.pair_after(call, unit)?,
            Item::Equipment {
                wing,
                country,
                variant,
                amount_raw,
            } => push(
                &mut strike.row.equipment,
                NuclearEquipmentLoss {
                    country,
                    wing,
                    variant,
                    amount_raw,
                },
            )?,
            Item::Crew {
                country,
                before,
                after,
            } => push(
                &mut strike.row.wings,
                NuclearWingLoss {
                    country,
                    manpower_before: before.into(),
                    manpower_after: after.into(),
                },
            )?,
            Item::Refused { part, reason } => strike.refuse(part, reason.as_bytes(), 1)?,
        }
    }
    if let Some(done) = current.take() {
        push(&mut rows, done.finish()?)?;
    }
    if rows.windows(2).any(|pair| pair[0].id >= pair[1].id) {
        return Err("nuclear strike invalid event order");
    }
    Ok(rows)
}
