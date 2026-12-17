use crate::{
    politics_changes::{self as hooks, Drained, Event, Kind},
    table_capture::grow_capacity,
};
use engine_allocation as allocation;
use engine_events::politics_sites::BalanceSnapshot;
use engine_native_memory::walk::Outcome;
use replay_data::{BranchId, rows::*};
use replay_frame::{frame::TableInput, frame::TableView};
use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
};

pub const N: usize = 5;
pub const TABLES: [TableId; N] = [
    TableId::CountryPowerDaily,
    TableId::CountryPowerChanges,
    TableId::CountryPowerDailyCosts,
    TableId::GovernmentChanges,
    TableId::PoliticsCaptureCoverage,
];
const ASSEMBLED: &str = "politics observations assembled by spool";
const EVENT_SEQUENCE_STRIDE: u64 = 5;
fn event_sequence(sequence: u64) -> u64 {
    let first = sequence
        .checked_mul(EVENT_SEQUENCE_STRIDE)
        .expect("politics sequence exhausted");
    first
        .checked_add(EVENT_SEQUENCE_STRIDE - 1)
        .expect("politics sequence exhausted");
    first
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    countries: usize,
    entries: usize,
    bytes: usize,
}

collector_primitives::capacity_max!(Capacities {
    countries,
    entries,
    bytes
});
impl Capacities {
    pub fn raise_for_countries(&mut self, slots: usize) {
        grow_capacity(&mut self.countries, slots);
        grow_capacity(&mut self.entries, slots);
    }
}
pub struct Captured {
    events: Vec<Event>,
    bytes: Vec<u8>,
    balances: Vec<BalanceSnapshot>,
    drained: Option<Result<Drained, &'static str>>,
    census: Outcome,
    handoff: Option<Result<hooks::Handoff, &'static str>>,
    cursors: Vec<hooks::LaneCursor>,
}
impl Captured {
    pub fn with_capacities(_capacity: &Capacities) -> Self {
        Self {
            events: Vec::new(),
            bytes: Vec::new(),
            balances: Vec::new(),
            drained: None,
            handoff: None,
            cursors: Vec::new(),
            census: Outcome::Unavailable { reason: ASSEMBLED },
        }
    }
    fn worker(capacity: &Capacities) -> io::Result<Self> {
        Ok(Self {
            events: allocation::default_vec(capacity.entries)?,
            bytes: allocation::default_vec(capacity.bytes)?,
            balances: allocation::default_vec(capacity.countries)?,
            drained: None,
            handoff: None,
            cursors: Vec::new(),
            census: Outcome::Unavailable { reason: ASSEMBLED },
        })
    }
    pub fn reset(&mut self) {
        self.drained = None;
        self.handoff = None;
        self.census = Outcome::Unavailable { reason: ASSEMBLED };
    }
    pub fn allocated_bytes(&self) -> usize {
        self.events.capacity() * size_of::<Event>()
            + self.bytes.capacity()
            + self.balances.capacity() * size_of::<BalanceSnapshot>()
            + self.cursors.capacity() * size_of::<hooks::LaneCursor>()
    }
    /// # Safety
    /// Caller holds exclusive `&mut` access to this frame while politics staging stays live for the
    /// active session (or an isolated test) and `politics_changes::release` is excluded. Different
    /// frames may grow concurrently across spool and sizing threads because `resize` locks `LOGS`.
    pub unsafe fn grow(&mut self, capacity: &mut Capacities) {
        if let Some(Ok(drain)) = self.drained {
            grow_capacity(&mut capacity.entries, drain.pending);
            grow_capacity(&mut capacity.bytes, drain.keys_required);
        }
        if let Outcome::Truncated { len, unread_rows } = self.census {
            grow_capacity(
                &mut capacity.countries,
                len.saturating_add(unread_rows as usize),
            );
        }
        // SAFETY: Caller guarantees live politics staging with `release` excluded; `resize` locks `LOGS`.
        unsafe { hooks::resize(capacity.entries, 0) };
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [Outcome::Unavailable { reason: ASSEMBLED }; N]
    }
    pub fn tables(&self) -> [TableView; N] {
        std::array::from_fn(|_| unavailable(ASSEMBLED))
    }
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }
    /// # Safety
    /// Caller must own the active session's capture or publication failure path when invalidating
    /// live politics observation.
    pub unsafe fn fail(&mut self, reason: &'static str) {
        // SAFETY: Caller owns the politics capture or publication failure path.
        unsafe { hooks::invalidate() };
        self.handoff = Some(Err(reason));
    }
    /// # Safety
    /// Only the admitted hour's sole observer boundary (or an isolated test holding
    /// `staging_test()`) may seal an offered generation and capture a handoff while staging lives.
    pub unsafe fn capture(&mut self) -> u64 {
        let started = crate::clock::qpc();
        self.handoff = Some(hooks::handoff_growing(&mut self.cursors));
        crate::clock::qpc().saturating_sub(started).max(0) as u64
    }
}
fn unavailable(reason: &str) -> TableView {
    crate::table_conversion::unavailable(reason)
}
fn input(rows: TableRows) -> TableInput {
    TableInput::Sampled(TableView::Complete(rows))
}
#[derive(Default)]
struct DailyEvents {
    instance: u32,
    hour: i32,
    rate: Option<Event>,
    pp: Option<Event>,
    cp: Option<Event>,
    costs: Vec<(Event, PowerIdentity)>,
}
#[derive(Default)]
pub struct Ledger {
    branch: Option<BranchId>,
    epoch: u64,
    cursor: u64,
    next: u64,
    hour: Option<i32>,
    balances: HashMap<u32, BalanceSnapshot>,
    next_balances: HashMap<u32, BalanceSnapshot>,
    daily: HashMap<u32, CountryPowerDailyRow>,
    costs: HashMap<u32, Vec<CountryPowerDailyCostRow>>,
    cost_countries: HashSet<u32>,
    cached_daily: Option<Arc<TableRows>>,
    cached_costs: Option<Arc<TableRows>>,
    lexical_index: Vec<u32>,
    lexical_source: Option<Arc<TableRows>>,
    pending_daily: HashMap<u32, DailyEvents>,
    invalid_daily: HashSet<u32>,
    deltas: HashMap<(u32, u8), i128>,
    party_ends: HashMap<u32, Option<u32>>,
    updated_daily: HashSet<u32>,
    scratch: Option<Box<Captured>>,
}
impl Ledger {
    /// # Safety
    /// Only the originating session's sole spool consumer may assemble this captured handoff, while
    /// the politics log retained by `captured` remains live and before `politics_changes::release`.
    pub unsafe fn assemble_owned(
        &mut self,
        branch: BranchId,
        hour: i32,
        captured: &Captured,
        countries: &[engine_native::ccountry::Row],
        outcome: Outcome,
        tables: &mut [TableInput],
    ) -> io::Result<()> {
        if allocation::capture_stopped() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        let pending = captured
            .handoff
            .and_then(Result::ok)
            .map_or(0, |h| h.pending());
        let bytes = captured
            .handoff
            .and_then(Result::ok)
            .map_or(0, |h| h.key_capacity());
        let mut scratch = match self.scratch.take() {
            Some(scratch) => scratch,
            None => Box::new(Captured::worker(&Capacities {
                countries: countries.len(),
                entries: pending,
                bytes,
            })?),
        };
        allocation::resize(&mut scratch.events, pending, Event::default())?;
        allocation::resize(&mut scratch.bytes, bytes, 0)?;
        allocation::resize(
            &mut scratch.balances,
            countries.len(),
            BalanceSnapshot::default(),
        )?;
        if allocation::capture_stopped() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        scratch.drained = Some(
            captured
                .handoff
                .unwrap_or(Err("politics handoff absent"))
                .and_then(|h| {
                    // SAFETY: Caller guarantees sole spool ownership while the politics log stays live.
                    unsafe { h.drain(&captured.cursors, &mut scratch.events, &mut scratch.bytes) }
                }),
        );
        scratch.census = match outcome {
            Outcome::Rows { len } => {
                let mut complete = true;
                for (row, dst) in countries[..len].iter().zip(&mut scratch.balances) {
                    if let Some((instance, party)) = row.politics_witness {
                        *dst = BalanceSnapshot {
                            country: row.id,
                            instance,
                            party,
                            pp: row.political_power_raw,
                            cp: row.command_power_raw,
                        };
                    } else {
                        complete = false;
                    }
                }
                if complete {
                    Outcome::Rows { len }
                } else {
                    Outcome::Unavailable {
                        reason: "politics country witness unreadable",
                    }
                }
            }
            _ => Outcome::Unavailable {
                reason: "politics country census incomplete",
            },
        };
        self.assemble_checked(branch, hour, &scratch, tables)?;
        if scratch.events.capacity() > 16 * 1024 {
            scratch.events = Vec::new();
        }
        if scratch.bytes.capacity() > 1024 * 1024 {
            scratch.bytes = Vec::new();
        }
        self.scratch = Some(scratch);
        Ok(())
    }
    fn assemble_checked(
        &mut self,
        branch: BranchId,
        hour: i32,
        captured: &Captured,
        tables: &mut [TableInput],
    ) -> io::Result<()> {
        if allocation::capture_stopped() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        if self.branch != Some(branch) {
            *self = Self {
                branch: Some(branch),
                ..Default::default()
            };
        }
        match &tables[TableId::LexicalTokens.index()] {
            TableInput::SharedComplete(shared) => {
                if !self
                    .lexical_source
                    .as_ref()
                    .is_some_and(|prev| Arc::ptr_eq(prev, shared))
                    && let TableRows::LexicalTokens(tokens) = &**shared
                {
                    self.lexical_index = build_lexical_index(tokens)?;
                    self.lexical_source = Some(Arc::clone(shared));
                }
            }
            TableInput::Sampled(TableView::Complete(TableRows::LexicalTokens(tokens))) => {
                let mut copied = allocation::vec(tokens.len())?;
                for row in tokens {
                    copied.push(replay_data::rows::LexicalTokenRow {
                        token: row.token,
                        literal: allocation::copy_vec(&row.literal)?,
                    });
                }
                self.lexical_index = build_lexical_index(&copied)?;
                self.lexical_source = Some(Arc::new(TableRows::LexicalTokens(copied)));
            }
            _ => {}
        }
        let drain = captured.drained.and_then(Result::ok);
        let epoch = drain.map_or(self.epoch, |d| d.epoch);
        let continuous = drain.is_some_and(|d| {
            d.epoch == self.epoch && d.first <= self.cursor && d.first + d.copied as u64 >= d.cursor
        }) && self.hour.and_then(|h| h.checked_add(1)) == Some(hour);
        let mut daily_changed = self.cached_daily.is_none() || self.cached_costs.is_none();
        if epoch != self.epoch {
            self.cursor = 0;
            self.next = 0;
            self.daily.clear();
            self.costs.clear();
            self.cost_countries.clear();
            self.pending_daily.clear();
            self.invalid_daily.clear();
            self.cached_daily = None;
            self.cached_costs = None;
            daily_changed = true;
        }
        if drain.is_some_and(|d| d.copied < d.pending) {
            hooks::short_handoff();
        }
        let mut changes = Vec::new();
        let mut governments = Vec::new();
        let mut deltas = std::mem::take(&mut self.deltas);
        let mut party_ends = std::mem::take(&mut self.party_ends);
        let mut updated_daily = std::mem::take(&mut self.updated_daily);
        deltas.clear();
        party_ends.clear();
        updated_daily.clear();
        if let Some(drain) = drain {
            for event in &captured.events[..drain.copied] {
                if event.epoch != epoch || event.sequence <= self.next {
                    continue;
                }
                let sequence = event_sequence(event.sequence);
                match event.kind {
                    Kind::Power => {
                        let delta = i128::from(event.after) - i128::from(event.before);
                        if event.sequence > self.cursor {
                            let key = (event.country, event.currency as u8);
                            let additional = usize::from(!deltas.contains_key(&key));
                            allocation::reserve_map(&mut deltas, additional)?;
                            *deltas.entry(key).or_default() += delta;
                        }
                        let identity = self.identity(event, &captured.bytes)?;
                        allocation::reserve_push_batch(&mut changes, 1)?;
                        changes.push(CountryPowerChangeRow {
                            country: event.country,
                            instance: event.instance,
                            sequence,
                            epoch,
                            hour: event.hour,
                            currency: event.currency,
                            operation: event.operation,
                            balance_before_raw: event.before,
                            balance_after_raw: RetiredI64(0),
                            requested_delta_raw: event.requested,
                            cause: event.cause,
                            site: event.site,
                            identity,
                            realized_delta_raw: Recorded::Value(event.after.wrapping_sub(event.before)),
                        });
                        if let Some(requested) = event.requested
                            && matches!(
                                event.site,
                                PowerSite::AddPoliticalPower
                                    | PowerSite::AddPoliticalPowerNoDeficit
                                    | PowerSite::SetPoliticalPower
                                    | PowerSite::ClearPolitics
                                    | PowerSite::AddCommandPower
                                    | PowerSite::AllocateCommandPower
                            )
                        {
                            let mut correction = delta - i128::from(requested);
                            let mut ordinal = 1;
                            while correction != 0 {
                                let amount = correction
                                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX))
                                    as i64;
                                allocation::reserve_push_batch(&mut changes, 1)?;
                                changes.push(CountryPowerChangeRow {
                                    country: event.country,
                                    instance: event.instance,
                                    sequence: sequence + ordinal,
                                    epoch,
                                    hour: event.hour,
                                    currency: event.currency,
                                    operation: PowerOperation::Clamp,
                                    balance_before_raw: event.after,
                                    balance_after_raw: RetiredI64(0),
                                    requested_delta_raw: Some(amount),
                                    cause: PowerCause::CapCorrection,
                                    site: event.site,
                                    identity: PowerIdentity::default(),
                                    realized_delta_raw: Recorded::Value(0),
                                });
                                correction -= i128::from(amount);
                                ordinal += 1;
                            }
                        }
                        if event.cause == PowerCause::DailyGain
                            && self.stage_daily(event, &captured.bytes)?
                        {
                            let additional = usize::from(!updated_daily.contains(&event.country));
                            allocation::reserve_set(&mut updated_daily, additional)?;
                            updated_daily.insert(event.country);
                        }
                    }
                    Kind::Daily | Kind::Cost => {
                        if self.stage_daily(event, &captured.bytes)? {
                            let additional = usize::from(!updated_daily.contains(&event.country));
                            allocation::reserve_set(&mut updated_daily, additional)?;
                            updated_daily.insert(event.country);
                        }
                    }
                    Kind::Government => {
                        if event.sequence > self.cursor {
                            let key = event.country;
                            let additional = usize::from(!party_ends.contains_key(&key));
                            allocation::reserve_map(&mut party_ends, additional)?;
                            party_ends.insert(key, event.parties[1]);
                        }
                        let key = |index| {
                            self.lexical_token(key_bytes(event, &captured.bytes, index))
                        };
                        allocation::reserve_push_batch(&mut governments, 1)?;
                        governments.push(GovernmentChangeRow {
                            country: event.country,
                            instance: event.instance,
                            sequence,
                            epoch,
                            hour: event.hour,
                            before_party: event.parties[0],
                            after_party: event.parties[1],
                            before_ideology: key(0),
                            after_ideology: key(1),
                            cause: event.government_cause,
                            actor_country: event.actor_country,
                            origin_kind: event.identity.origin_kind,
                            origin_token: event.identity.value(5),
                            origin_key: allocation::copy_vec(key_bytes(event, &captured.bytes, 2))?,
                            site: event.site,
                        });
                    }
                }
            }
        }
        if !updated_daily.is_empty() {
            daily_changed = true;
            for &country in &updated_daily {
                self.publish_daily(country, epoch)?;
            }
        }
        self.updated_daily = updated_daily;
        let mut coverage = Vec::new();
        if let Outcome::Rows { len } = captured.census {
            let mut current = std::mem::take(&mut self.next_balances);
            current.clear();
            for now in &captured.balances[..len] {
                let previous = self.balances.get(&now.country);
                let mut streams = 0;
                if continuous && let Some(old) = previous {
                    streams = PoliticsCaptureCoverageRow::PP
                        | PoliticsCaptureCoverageRow::CP
                        | PoliticsCaptureCoverageRow::GOVERNMENT;
                    for (currency, before, after, bit) in [
                        (
                            PowerCurrency::Political,
                            old.pp,
                            now.pp,
                            PoliticsCaptureCoverageRow::PP,
                        ),
                        (
                            PowerCurrency::Command,
                            Some(old.cp),
                            Some(now.cp),
                            PoliticsCaptureCoverageRow::CP,
                        ),
                    ] {
                        if let (Some(before), Some(after)) = (before, after) {
                            let observed = deltas
                                .get(&(now.country, currency as u8))
                                .copied()
                                .unwrap_or(0);
                            let missing = i128::from(after) - i128::from(before) - observed;
                            if missing != 0 {
                                streams &= !bit;
                                hooks::mismatch(now.country, hour, currency, missing);
                            }
                        } else {
                            streams &= !bit;
                        }
                    }
                    if party_ends.get(&now.country).copied().unwrap_or(old.party) != now.party {
                        streams &= !PoliticsCaptureCoverageRow::GOVERNMENT;
                        hooks::government_mismatch();
                    }
                    if self.cost_countries.contains(&now.country)
                        && !self.invalid_daily.contains(&now.country)
                    {
                        streams |= PoliticsCaptureCoverageRow::PP_DAILY_COSTS;
                    }
                }
                allocation::reserve_push_batch(&mut coverage, 1)?;
                coverage.push(PoliticsCaptureCoverageRow {
                    country: now.country,
                    instance: now.instance,
                    epoch,
                    since_hour: self
                        .hour
                        .filter(|_| continuous && previous.is_some())
                        .unwrap_or(hour),
                    through_hour: hour,
                    streams,
                });
                let additional = usize::from(!current.contains_key(&now.country));
                allocation::reserve_map(&mut current, additional)?;
                current.insert(now.country, *now);
            }
            let daily_before = self.daily.len();
            let costs_before = self.cost_countries.len();
            self.daily
                .retain(|country, _| current.contains_key(country));
            self.cost_countries
                .retain(|country| self.daily.contains_key(country));
            self.costs
                .retain(|country, _| self.daily.contains_key(country));
            daily_changed |=
                self.daily.len() != daily_before || self.cost_countries.len() != costs_before;
            self.pending_daily.retain(|country, batch| {
                current.contains_key(country)
                    && (batch.hour == hour || batch.hour.checked_add(1) == Some(hour))
            });
            self.invalid_daily
                .retain(|country| current.contains_key(country));
            self.next_balances = std::mem::replace(&mut self.balances, current);
        } else {
            self.balances.clear();
        }
        self.deltas = deltas;
        self.party_ends = party_ends;
        if daily_changed {
            let mut daily = allocation::collect_vec(self.daily.values().cloned())?;
            daily.sort_unstable_by_key(RowCodec::key);
            let added_count = self
                .costs
                .values()
                .try_fold(0, |count, rows| allocation::add(count, rows.len()))?;
            let keep_cached = |row: &CountryPowerDailyCostRow| {
                self.cost_countries.contains(&row.country)
                    && !self.updated_daily.contains(&row.country)
                    && !self.costs.contains_key(&row.country)
            };
            let mut costs = match self.cached_costs.take() {
                Some(previous) => match Arc::try_unwrap(previous) {
                    Ok(TableRows::CountryPowerDailyCosts(mut existing)) => {
                        existing.retain(keep_cached);
                        allocation::reserve(&mut existing, added_count)?;
                        existing
                    }
                    Ok(_) => allocation::vec(added_count)?,
                    Err(shared) => {
                        let retained = if let TableRows::CountryPowerDailyCosts(rows) = &*shared {
                            rows.iter().filter(|row| keep_cached(row)).count()
                        } else {
                            0
                        };
                        let mut copied = allocation::vec(allocation::add(retained, added_count)?)?;
                        if let TableRows::CountryPowerDailyCosts(rows) = &*shared {
                            for row in rows {
                                if keep_cached(row) {
                                    copied.push(copy_cost(row)?);
                                }
                            }
                        }
                        copied
                    }
                },
                None => allocation::vec(added_count)?,
            };
            for (_, rows) in self.costs.drain() {
                costs.extend(rows);
            }
            costs.sort_unstable_by_key(RowCodec::key);
            if allocation::capture_stopped() {
                return Err(io::ErrorKind::OutOfMemory.into());
            }
            self.cached_daily = Some(Arc::new(TableRows::CountryPowerDaily(daily)));
            self.cached_costs = Some(Arc::new(TableRows::CountryPowerDailyCosts(costs)));
        }
        if allocation::capture_stopped() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        self.hour = Some(hour);
        self.epoch = epoch;
        if let Some(drain) = drain {
            self.cursor = drain.cursor;
            self.next = drain.first + drain.copied as u64;
        }
        changes.sort_unstable_by_key(|row| (row.country, row.sequence));
        governments.sort_unstable_by_key(|row| (row.country, row.sequence));
        coverage.sort_unstable_by_key(RowCodec::key);
        let failed = captured.drained.and_then(Result::err);
        let publish = |rows: TableRows| {
            failed.map_or_else(
                || input(rows),
                |reason| TableInput::Sampled(unavailable(reason)),
            )
        };
        let publish_shared = |rows: &Option<Arc<TableRows>>| {
            failed.map_or_else(
                || TableInput::SharedComplete(Arc::clone(rows.as_ref().expect("cached daily"))),
                |reason| TableInput::Sampled(unavailable(reason)),
            )
        };
        tables[TableId::CountryPowerChanges.index()] =
            publish(TableRows::CountryPowerChanges(changes));
        tables[TableId::GovernmentChanges.index()] =
            publish(TableRows::GovernmentChanges(governments));
        tables[TableId::PoliticsCaptureCoverage.index()] =
            if matches!(captured.census, Outcome::Rows { .. }) {
                input(TableRows::PoliticsCaptureCoverage(coverage))
            } else {
                TableInput::Sampled(unavailable("politics balance census incomplete"))
            };
        tables[TableId::CountryPowerDaily.index()] = publish_shared(&self.cached_daily);
        tables[TableId::CountryPowerDailyCosts.index()] = publish_shared(&self.cached_costs);
        Ok(())
    }
    fn stage_daily(&mut self, event: &Event, bytes: &[u8]) -> io::Result<bool> {
        if event.hour.rem_euclid(24) != 0 {
            let additional = usize::from(!self.invalid_daily.contains(&event.country));
            allocation::reserve_set(&mut self.invalid_daily, additional)?;
            self.invalid_daily.insert(event.country);
            hooks::daily_failure();
            return Ok(false);
        }
        let identity = self.identity(event, bytes)?;
        let additional = usize::from(!self.pending_daily.contains_key(&event.country));
        allocation::reserve_map(&mut self.pending_daily, additional)?;
        let batch = self
            .pending_daily
            .entry(event.country)
            .or_insert_with(|| DailyEvents {
                instance: event.instance,
                hour: event.hour,
                ..Default::default()
            });
        if batch.hour != event.hour {
            *batch = DailyEvents {
                instance: event.instance,
                hour: event.hour,
                ..Default::default()
            };
        }
        match event.kind {
            Kind::Daily => batch.rate = Some(*event),
            Kind::Cost => {
                allocation::reserve_push_batch(&mut batch.costs, 1)?;
                batch.costs.push((*event, identity));
            }
            Kind::Power if event.currency == PowerCurrency::Political => batch.pp = Some(*event),
            Kind::Power => batch.cp = Some(*event),
            Kind::Government => unreachable!(),
        }
        Ok(true)
    }
    fn publish_daily(&mut self, country: u32, epoch: u64) -> io::Result<()> {
        let batch = &self.pending_daily[&country];
        let mut daily = CountryPowerDailyRow {
            country,
            instance: batch.instance,
            epoch,
            day_hour: batch.hour,
            ..Default::default()
        };
        self.invalid_daily.remove(&country);
        self.costs.remove(&country);
        self.cost_countries.remove(&country);
        if let (Some(rate), Some(pp)) = (batch.rate, batch.pp) {
            if pp.requested == Some(rate.net) {
                daily.pp_gross_gain_raw = Some(rate.gross);
                daily.pp_cost_raw = Some(rate.cost);
                daily.pp_net_gain_raw = Some(rate.net);
                daily.pp_realized_delta_raw = Some(pp.after.wrapping_sub(pp.before));
                daily.pp_sequence = Some(event_sequence(pp.sequence));
                let sum = batch
                    .costs
                    .iter()
                    .fold(0i64, |sum, (event, _)| sum.wrapping_add(event.cost));
                if sum == rate.cost {
                    let mut costs = allocation::vec(batch.costs.len())?;
                    for (ordinal, (event, identity)) in batch.costs.iter().enumerate() {
                        costs.push(CountryPowerDailyCostRow {
                            country,
                            instance: event.instance,
                            ordinal: ordinal as u32,
                            epoch,
                            day_hour: batch.hour,
                            pp_sequence: event_sequence(pp.sequence),
                            component: event.component,
                            cost_raw: event.cost,
                            cause: event.cause,
                            site: event.site,
                            identity: copy_identity(identity)?,
                        });
                    }
                    allocation::reserve_map(&mut self.costs, 1)?;
                    allocation::reserve_set(&mut self.cost_countries, 1)?;
                    self.costs.insert(country, costs);
                    self.cost_countries.insert(country);
                } else {
                    let additional = usize::from(!self.invalid_daily.contains(&country));
                    allocation::reserve_set(&mut self.invalid_daily, additional)?;
                    self.invalid_daily.insert(country);
                    hooks::daily_failure();
                }
            } else {
                let additional = usize::from(!self.invalid_daily.contains(&country));
                allocation::reserve_set(&mut self.invalid_daily, additional)?;
                self.invalid_daily.insert(country);
                hooks::daily_failure();
            }
        } else if batch.rate.is_some() || batch.pp.is_some() {
            let additional = usize::from(!self.invalid_daily.contains(&country));
            allocation::reserve_set(&mut self.invalid_daily, additional)?;
            self.invalid_daily.insert(country);
        }
        if let Some(cp) = batch.cp {
            daily.cp_gain_raw = cp.requested;
            daily.cp_realized_delta_raw = Some(cp.after.wrapping_sub(cp.before));
            daily.cp_sequence = Some(event_sequence(cp.sequence));
        }
        let additional = usize::from(!self.daily.contains_key(&country));
        allocation::reserve_map(&mut self.daily, additional)?;
        self.daily.insert(country, daily);
        Ok(())
    }
    fn lexical_token(&self, literal: &[u8]) -> Option<u32> {
        let Some(TableRows::LexicalTokens(tokens)) = self.lexical_source.as_deref() else {
            return None;
        };
        if self.lexical_index.is_empty() {
            return None;
        }
        let mask = self.lexical_index.len() - 1;
        let mut slot = hash_lexical(literal) as usize & mask;
        loop {
            let entry = self.lexical_index[slot];
            if entry == u32::MAX {
                return None;
            }
            let row = &tokens[entry as usize];
            if row.literal.as_slice() == literal {
                return Some(row.token);
            }
            slot = (slot + 1) & mask;
        }
    }
    fn identity(&self, event: &Event, bytes: &[u8]) -> io::Result<PowerIdentity> {
        let value = event.identity;
        let item_key = allocation::copy_vec(key_bytes(event, bytes, 0))?;
        Ok(PowerIdentity {
            action: value.action,
            item_token: value
                .value(0)
                .or_else(|| self.lexical_token(&item_key)),
            item_key,
            slot_key: allocation::copy_vec(key_bytes(event, bytes, 1))?,
            character: value.value(1),
            object_kind: value.object_kind,
            object_reference: value.object_reference(),
            target_country: value.value(2),
            target_state: value.value(3),
            target_region: value.value(4),
            origin_kind: value.origin_kind,
            origin_token: value.value(5),
            origin_key: allocation::copy_vec(key_bytes(event, bytes, 2))?,
        })
    }
}
fn hash_lexical(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash ^ (hash >> 32)
}
fn build_lexical_index(tokens: &[replay_data::rows::LexicalTokenRow]) -> io::Result<Vec<u32>> {
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let slots = tokens
        .len()
        .checked_mul(2)
        .and_then(usize::checked_next_power_of_two)
        .ok_or_else(allocation::oom)?
        .max(16);
    let mut table = allocation::filled(slots, u32::MAX)?;
    let mask = slots - 1;
    for (index, row) in tokens.iter().enumerate() {
        let index = u32::try_from(index).map_err(|_| allocation::oom())?;
        let mut slot = hash_lexical(&row.literal) as usize & mask;
        loop {
            let existing = table[slot];
            if existing == u32::MAX || tokens[existing as usize].literal == row.literal {
                table[slot] = index;
                break;
            }
            slot = (slot + 1) & mask;
        }
    }
    Ok(table)
}
fn copy_identity(value: &PowerIdentity) -> io::Result<PowerIdentity> {
    Ok(PowerIdentity {
        action: value.action,
        item_token: value.item_token,
        item_key: allocation::copy_vec(&value.item_key)?,
        slot_key: allocation::copy_vec(&value.slot_key)?,
        character: value.character,
        object_kind: value.object_kind,
        object_reference: value.object_reference,
        target_country: value.target_country,
        target_state: value.target_state,
        target_region: value.target_region,
        origin_kind: value.origin_kind,
        origin_token: value.origin_token,
        origin_key: allocation::copy_vec(&value.origin_key)?,
    })
}
fn copy_cost(value: &CountryPowerDailyCostRow) -> io::Result<CountryPowerDailyCostRow> {
    Ok(CountryPowerDailyCostRow {
        country: value.country,
        instance: value.instance,
        ordinal: value.ordinal,
        epoch: value.epoch,
        day_hour: value.day_hour,
        pp_sequence: value.pp_sequence,
        component: value.component,
        cost_raw: value.cost_raw,
        cause: value.cause,
        site: value.site,
        identity: copy_identity(&value.identity)?,
    })
}
fn key_bytes<'a>(event: &Event, bytes: &'a [u8], index: usize) -> &'a [u8] {
    let key = event.identity.keys[index];
    bytes
        .get(key.address..key.address.saturating_add(key.len))
        .unwrap_or_default()
}
