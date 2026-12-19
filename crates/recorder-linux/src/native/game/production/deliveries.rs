use super::{
    Game, Line, MILITARY, NAVAL, RAILWAY_GUN, Result, Rva, SHIP_REFIT, cproduction_line, line,
    status,
};
use crate::native::{
    factories::PRODUCTION_STATUS,
    game::{
        COUNTRY, COUNTRY_PRODUCTION, CURRENT_GAME, LOCAL_PLAYER, OBSERVED_COUNTRY,
        buildings::construction,
    },
};
use collector_output::{
    construction_ic, construction_tables,
    line_output::{Drained, Entry, OutputKind},
    line_tables::{self, Captured, Receipt, Totals},
    rocket_output,
};
use engine_executable::native_values::equipment_variant::REFERENCE_TYPE;
use engine_native::{ccountry, cgame_state};
use engine_production::line_output_sites::{
    ROCKET_SPEED, ROCKET_STATUS, ROCKET_VARIANT, RocketFailure, RocketTick, UNIT_SCALE,
};
use engine_sites::linux::DELIVERY_RETURNS;
use replay_data::rows::{ConversionSource, OutputPurpose, TableId};
use replay_frame::frame::{FrameInput, READ_TIME_NOT_RECORDED, TableInput, TableView};

const ROCKET: Rva = Rva(0x449b670);
pub(in crate::native::game) const INSTANT_CONSTRUCTION: Rva = Rva(0x45a1788);
const INSTANT_ARMY_TRAINING: Rva = Rva(0x45a178b);
const ROCKET_DESIGN_COST: usize = 0x370;
const SOURCE_DESIGN: usize = 0x30;

struct Delivery {
    line: usize,
    variant: usize,
    amount: i64,
    doubled: bool,
}

// The serial production pass removes completed lines before the hourly census.
// Keep only the delivery awaiting its credit, scoped to this country's pass.
#[derive(Default)]
pub(in crate::native) struct Batch {
    pending: Option<Delivery>,
    rocket: Option<(usize, RocketTick)>,
    construction: construction::output::Batch,
    entries: Vec<Entry>,
    failure: Option<&'static str>,
}

#[cfg(target_arch = "x86_64")]
impl Batch {
    pub(in crate::native) fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.pending.is_none()
            && self.failure.is_none()
            && self.construction.is_empty()
    }

    pub(in crate::native) fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
        self.construction.failure.get_or_insert(reason);
    }

    pub(in crate::native) fn construction(
        &mut self,
        game: &Game,
        regs: &libc::user_regs_struct,
        site: Rva,
    ) {
        if let Err(reason) = self.construction.observe(game, regs, site) {
            self.construction.failure.get_or_insert(reason);
        }
    }

    pub(in crate::native) fn delivery(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        if self.receive(game, regs).is_err() {
            self.entries.push(Entry {
                kind: OutputKind::UnknownDelivery,
                ..Entry::default()
            });
        }
    }

    fn receive(&mut self, game: &Game, regs: &libc::user_regs_struct) -> Result<()> {
        let caller = game.pointer(regs.rsp as usize, 0)?;
        let source = game
            .image
            .which(caller)
            .ok_or("unknown native delivery caller")?;
        let [military, naval, railway, refit, rocket] = DELIVERY_RETURNS;
        let variant = regs.rsi as usize;
        let amount = regs.rdx as i64;
        if source == rocket {
            let scope = self
                .rocket
                .take()
                .filter(|&(line, _)| line == regs.rbx as usize);
            let design = game.variant(variant).unwrap_or(0);
            let rocket_output::Entry::Delivery {
                country,
                variant,
                units,
                coherent,
            } = rocket_output::Entry::delivery(scope.map(|(_, tick)| tick), design, amount)
            else {
                return Err("invalid native rocket delivery");
            };
            self.entries.push(Entry {
                kind: OutputKind::Delivery {
                    units_known: units.is_some(),
                },
                country,
                variant,
                units: units.unwrap_or_default(),
                exact: coherent && units.is_some(),
                ..Entry::default()
            });
            return Ok(());
        }
        // Each caller preserves its production line across the delivery call.
        let line = if source == military || source == naval {
            regs.r14 as usize
        } else if source == railway || source == refit {
            regs.rbx as usize
        } else {
            return Err("unsupported native delivery caller");
        };
        self.pending = Some(Delivery {
            line,
            variant,
            amount,
            doubled: self.pending.is_some(),
        });
        Ok(())
    }

    pub(in crate::native) fn credit(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let result = game.production_credit(
            regs.rdi as usize,
            regs.rsi as i64,
            regs.rdx as i32,
            self.pending.take(),
        );
        match result {
            Ok(entry) => self.entries.push(entry),
            Err(reason) => {
                self.failure.get_or_insert(reason);
            }
        }
    }

    pub(in crate::native) fn rocket(&mut self, game: &Game, regs: &libc::user_regs_struct) {
        let line = regs.rdi as usize;
        self.rocket = game.rocket_spending(line).map(|tick| (line, tick));
        if let Some((_, tick)) = self.rocket {
            let exact = tick.failure == RocketFailure::None;
            self.entries.push(Entry {
                kind: OutputKind::Spending(tick.failure),
                country: tick.country,
                variant: tick.variant,
                spending: exact.then_some((tick.spent_raw, tick.instant_raw)),
                exact,
                ..Entry::default()
            });
        }
    }
}

impl Game {
    pub(in crate::native::game) fn production_owner(&self, manager: usize) -> Result<u32> {
        self.check(manager, PRODUCTION_STATUS, "native output status mismatch")?;
        let owner = self.pointer(manager, status::COUNTRY)?;
        self.check(owner, COUNTRY, "native output country mismatch")?;
        let country = self.field(owner, ccountry::ID)?;
        if country == 0 || self.pointer(owner, COUNTRY_PRODUCTION)? != manager {
            return Err("native output owner mismatch");
        }
        Ok(country)
    }

    pub(in crate::native::game) fn viewing_owner(&self, country: u32) -> Result<bool> {
        let state = self.pointer(self.site(CURRENT_GAME)?, 0)?;
        let player = self.field::<i32>(state, LOCAL_PLAYER)?;
        let viewing = if player > 0 {
            player as u32
        } else {
            self.field(state, OBSERVED_COUNTRY)?
        };
        if country == viewing || viewing == 0 {
            return Ok(country == viewing);
        }
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let slot = |id| {
            self.field::<u32>(
                links
                    .element(id, 4)
                    .ok_or("native output country link missing")?,
                0,
            )
        };
        Ok(slot(country)? == slot(viewing)?)
    }

    fn production_credit(
        &self,
        pointer: usize,
        speed: i64,
        credit: i32,
        delivery: Option<Delivery>,
    ) -> Result<Entry> {
        let body = Line::read(self, pointer)?;
        let class = self
            .image
            .which(body.pointer(0)?)
            .ok_or("unknown native production line")?;
        let line = body.field(cproduction_line::REFERENCE_TYPE)?;
        if line == 0 {
            return Err("native output line has no handle");
        }
        let country = self.production_owner(body.pointer(cproduction_line::PRODUCTION_STATUS)?)?;
        let design = body.pointer(line::EQUIPMENT_VARIANT)?;
        let variant = self.variant(design)?;
        let purpose = match class {
            MILITARY => match self.line_is_converting(&body, design) {
                Ok(true) => OutputPurpose::Converted,
                Ok(false) => OutputPurpose::New,
                Err(_) => OutputPurpose::Unknown,
            },
            NAVAL | RAILWAY_GUN => OutputPurpose::New,
            SHIP_REFIT => OutputPurpose::Refit,
            _ => return Err("unsupported native production line"),
        };
        let conversion = (purpose == OutputPurpose::Converted).then(|| {
            self.conversion_source(pointer)
                .unwrap_or((ConversionSource::Unreadable, 0))
        });
        // A blocked launch can earn credit without actually delivering a ship.
        let (units, exact) = match delivery {
            None => (0, true),
            Some(item)
                if !item.doubled
                    && item.line == pointer
                    && item.variant == design
                    && credit >= 0
                    && item.amount == i64::from(credit) * UNIT_SCALE =>
            {
                (credit, true)
            }
            Some(_) => (0, false),
        };
        Ok(Entry {
            kind: OutputKind::Equipment,
            line,
            country,
            variant,
            mio: body.field(line::INDUSTRIAL_ORGANISATION_CID)?,
            units,
            credit,
            spending: self.production_spending(class, country, speed).ok(),
            exact,
            purpose,
            conversion,
        })
    }

    fn production_spending(&self, class: Rva, country: u32, speed: i64) -> Result<(i64, i64)> {
        let instant = self.field::<u8>(self.site(INSTANT_CONSTRUCTION)?, 0)? != 0
            || (matches!(class, NAVAL | RAILWAY_GUN)
                && self.field::<u8>(self.site(INSTANT_ARMY_TRAINING)?, 0)? != 0
                && self.viewing_owner(country)?);
        Ok(if instant { (0, speed) } else { (speed, 0) })
    }

    fn conversion_source(&self, line: usize) -> Result<(ConversionSource, u64)> {
        let sources = self.array(line, line::CONVERSION_SOURCES, 8)?;
        let first = if sources.count == 0 {
            0
        } else {
            self.pointer(sources.data, 0)?
        };
        let source = if first == 0 {
            0
        } else {
            self.field::<u64>(first, SOURCE_DESIGN)?
        };
        if source == 0 {
            Ok((ConversionSource::NoStock, 0))
        } else if source as u32 == REFERENCE_TYPE {
            Ok((ConversionSource::Design, source))
        } else {
            Err("native conversion source is not an equipment variant")
        }
    }

    fn rocket_spending(&self, pointer: usize) -> Option<RocketTick> {
        let design = self.pointer(pointer, ROCKET_VARIANT);
        if design == Ok(0) {
            return None;
        }
        let mut tick = RocketTick {
            country: self
                .pointer(pointer, ROCKET_STATUS)
                .and_then(|status| self.production_owner(status))
                .unwrap_or(0),
            variant: design
                .and_then(|pointer| self.variant(pointer))
                .unwrap_or(0),
            ..RocketTick::default()
        };
        if tick.country == 0 {
            tick.failure = RocketFailure::Country;
        } else if let Ok(design) = design
            && tick.variant != 0
        {
            match self.rocket_amounts(pointer, design) {
                Ok((spent, instant)) => {
                    tick.spent_raw = spent;
                    tick.instant_raw = instant;
                }
                Err(reason) => tick.failure = reason,
            }
        } else {
            tick.failure = RocketFailure::Design;
        }
        Some(tick)
    }

    fn rocket_amounts(
        &self,
        pointer: usize,
        design: usize,
    ) -> std::result::Result<(i64, i64), RocketFailure> {
        self.check(pointer, ROCKET, "native rocket line mismatch")
            .map_err(|_| RocketFailure::Line)?;
        let speed = self
            .field::<i64>(pointer, ROCKET_SPEED)
            .map_err(|_| RocketFailure::Amount)?;
        let instant = self
            .site(INSTANT_CONSTRUCTION)
            .and_then(|flag| self.field::<u8>(flag, 0))
            .map_err(|_| RocketFailure::Instant)?;
        if instant == 0 {
            return Ok((speed, 0));
        }
        let cost = self
            .field(design, ROCKET_DESIGN_COST)
            .map_err(|_| RocketFailure::Instant)?;
        Ok((0, speed.max(cost)))
    }
}

#[derive(Default)]
struct Interval<T> {
    entries: Vec<T>,
    failure: Option<&'static str>,
    cursor: u64,
}

impl<T> Interval<T> {
    fn append(&mut self, entries: Vec<T>, failure: Option<&'static str>) {
        self.entries.extend(entries);
        self.failure = self.failure.or(failure);
    }

    fn drain(&mut self, epoch: u64) -> (Result<Drained>, Vec<T>) {
        let entries = std::mem::take(&mut self.entries);
        let first = self.cursor;
        let count = entries.len();
        let Some(cursor) = first.checked_add(count as u64) else {
            return (Err("native production interval cursor overflow"), entries);
        };
        self.cursor = cursor;
        let drained = match self.failure.take() {
            Some(reason) => Err(reason),
            None => Ok(Drained {
                epoch,
                first,
                cursor,
                copied: count,
                pending: count,
            }),
        };
        (drained, entries)
    }
}

#[derive(Default)]
pub(in crate::native) struct Output {
    armed: bool,
    baseline: bool,
    lines: Interval<Entry>,
    construction: Interval<construction_ic::Entry>,
    totals: Totals,
    construction_totals: construction_tables::Totals,
}

impl Output {
    pub(in crate::native) fn begin(&mut self, armed: bool) {
        *self = Self {
            armed,
            ..Self::default()
        };
    }

    pub(in crate::native) fn observe(&mut self, mut batch: Batch) {
        if batch.pending.is_some() {
            batch
                .failure
                .get_or_insert("native delivery was not followed by production credit");
        }
        self.lines.append(batch.entries, batch.failure);
        let (entries, failure) = batch.construction.finish();
        self.construction.append(entries, failure);
    }

    fn unavailable(frame: &mut FrameInput, reason: &'static str) -> [Receipt; 2] {
        for table in line_tables::TABLES
            .into_iter()
            .chain(construction_tables::TABLES)
        {
            frame.tables[table.index()] = TableInput::Sampled(TableView::Unavailable {
                reason: reason.into(),
            });
        }
        [Receipt::default(); 2]
    }

    pub(in crate::native) fn assemble(
        &mut self,
        frame: &mut FrameInput,
        active: bool,
        follows: bool,
    ) -> [Receipt; 2] {
        if !active || !self.armed {
            *self = Self::default();
            return Self::unavailable(frame, "Native production events are not being observed");
        }
        if !follows {
            self.totals = Totals::default();
            self.construction_totals = construction_tables::Totals::default();
            self.baseline = false;
        }
        let (drained, entries) = self.lines.drain(frame.branch);
        let captured = Captured::from_entries(drained, entries);
        self.totals
            .assemble(frame.branch, frame.hour, &captured, &mut frame.tables);
        let (drained, entries) = self.construction.drain(frame.branch);
        let captured = construction_tables::Captured::from_entries(drained, entries);
        self.construction_totals
            .assemble(frame.branch, frame.hour, &captured, &mut frame.tables);
        // Seed both censuses, but withhold the interval preceding attachment.
        if !self.baseline {
            self.baseline = true;
            return Self::unavailable(frame, "Native production observation has just started");
        }
        for table in line_tables::TABLES
            .into_iter()
            .chain(construction_tables::TABLES)
        {
            // An off-slot carry retains the last census's sample hour.
            if matches!(
                frame.tables[table.index()],
                TableInput::Sampled(TableView::Complete(_))
            ) {
                frame.metrics.table_ns[table.index()] = READ_TIME_NOT_RECORDED;
            }
        }
        [
            self.totals
                .receipt(&frame.tables[TableId::ProductionLineOutput.index()]),
            self.construction_totals
                .receipt(&frame.tables[TableId::ConstructionLineOutput.index()]),
        ]
    }

    pub(in crate::native) fn written(&mut self, [lines, construction]: [Receipt; 2]) {
        self.totals.written(lines);
        self.construction_totals.written(construction);
    }
}
