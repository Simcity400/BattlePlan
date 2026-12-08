use super::*;
use engine_allocation as allocation;

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let mut failure = None;
        let mut raise = |index: usize, result: Result<usize, &'static str>| match result {
            Ok(count) => self.rows[index] = self.rows[index].max(count),
            Err(reason) => {
                failure.get_or_insert(reason);
            }
        };
        raise(
            1,
            collector_extended_support::demand::rows(cair_base::count(memory, base, state)),
        );
        let aces = cace::count(memory, base, state);
        raise(3, collector_extended_support::demand::rows(aces.outcome));
        self.ace_names = self.ace_names.max(aces.required_bytes);
        raise(
            4,
            collector_extended_support::demand::rows(cloop_history::count(memory, base, state)),
        );
        if let Err(reason) = self.presize_missions(memory, base, state) {
            failure.get_or_insert(reason);
        }
        if let Err(reason) = self.sorties.presize(memory, base, state) {
            failure.get_or_insert(reason);
        }
        failure.map_or(Ok(()), Err)
    }
}

fn reserve_to<T>(rows: &mut Vec<T>, len: usize) -> std::io::Result<()> {
    let additional = len.saturating_sub(rows.len());
    allocation::reserve(rows, additional)
}

pub const AIR_BASES_N: usize = 3;
const BASES_MASK: u32 = 0x01;
pub(super) const AIR_REGISTRATIONS_MASK: u32 = 0x02;
const AIR_ACES_MASK: u32 = 0x04;
const AIR_BASES_CENSUS_MASK: u32 = 0x07;
const BASE_VECTORS_MASK: u32 = 0x03;

const REG_MIRROR_BATCH: usize = 64;

#[derive(Debug, Default)]
pub struct AirBasesJob {
    pub log: RawLog<AIR_BASES_N>,
    pub carrier: carrier::Job,
    pub state_fuel: super::state_fuel_inputs::Packet,
    pub game_state: usize,
    pub registration_demand: Option<[usize; 2]>,
    pub(super) aces_active: bool,
    pub(super) census: Vec<(usize, u32)>,
    pub roster: ccountry::RosterSnapshot,
    pub(super) seen_links: Vec<(u32, u32)>,
    pub(super) seen_link_index: Vec<usize>,
    pub(super) required_census: usize,
    pub(super) required_links: usize,
    pub(super) capacity_charge: collector_primitives::raw_memory::Charge,
    pub slot_run: crate::air_base_changes::SlotRun,
    pub slot_report: crate::air_base_changes::SlotReport,
    pub carry: CarryRun,
    pub registration_store: Option<Box<super::RegistrationStore>>,
    pub(super) reached: Reached,
    pub segments: Vec<HeldSegment>,
    pub registration_work: collector_observers::air_base_carry_changes::Work,
    pub(super) shards: Vec<AirBasesShard>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldSegment {
    pub handle: u64,
    pub pointer: usize,
    pub id: u64,
    pub carried_raw: Option<std::sync::Arc<super::registration_store::CarriedRaw>>,
}

#[derive(Clone, Copy)]
pub struct CarryRun {
    pub changes: &'static dyn collector_observers::air_base_carry_changes::Changes,
}

impl Default for CarryRun {
    fn default() -> Self {
        Self {
            changes: &collector_observers::air_base_carry_changes::Observer,
        }
    }
}

impl std::fmt::Debug for CarryRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CarryRun").finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub(super) struct Reached {
    links: Vec<(u32, u32)>,
    containers: Vec<usize>,
    pools: Vec<usize>,
    wings: Vec<usize>,
    lost: bool,
}

impl Reached {
    fn clear(&mut self) {
        self.links.clear();
        self.containers.clear();
        self.pools.clear();
        self.wings.clear();
        self.lost = false;
    }

    fn link(&mut self, country: u32, slot: u32) {
        if allocation::advisory(|| allocation::reserve(&mut self.links, 1)).is_ok() {
            self.links.push((country, slot));
        } else {
            self.lost = true;
        }
    }

    fn pool(&mut self, pool: usize) {
        if allocation::advisory(|| allocation::reserve(&mut self.pools, 1)).is_ok() {
            self.pools.push(pool);
        } else {
            self.lost = true;
        }
    }

    fn container(&mut self, container: usize) {
        if allocation::advisory(|| allocation::reserve(&mut self.containers, 1)).is_ok() {
            self.containers.push(container);
        } else {
            self.lost = true;
        }
    }

    fn wing(&mut self, wing: usize) {
        if allocation::advisory(|| allocation::reserve(&mut self.wings, 1)).is_ok() {
            self.wings.push(wing);
        } else {
            self.lost = true;
        }
    }
}

impl AirBasesJob {
    pub fn new() -> Self {
        let mut job = Self {
            carrier: carrier::Job::new(),
            ..Self::default()
        };
        job.presize_countries();
        job
    }

    pub fn clear(&mut self) {
        self.log.clear();
        self.carrier.clear();
        self.state_fuel.clear();
        self.game_state = 0;
        self.registration_demand = None;
        self.aces_active = false;
        self.census.clear();
        self.roster.clear();
        self.seen_links.clear();
        self.seen_link_index.fill(usize::MAX);
        self.required_census = 0;
        self.required_links = 0;
        self.slot_report = Default::default();
        self.segments.clear();
        self.registration_work = Default::default();
    }

    pub fn grow_for_next(&self) -> bool {
        self.log.grow_for_next()
            || self.required_census > self.census.capacity()
            || self.required_links > self.seen_links.capacity()
            || self.roster.required() > self.roster.capacity()
            || self.carrier.grow_for_next()
    }

    pub fn grow(&mut self) {
        engine_allocation::advisory(|| self.grow_hints());
    }

    fn grow_hints(&mut self) {
        fn grow_to<T>(rows: &mut Vec<T>, required: usize) {
            if required > rows.capacity() {
                let _ = allocation::reserve_exact(rows, required - rows.len());
            }
        }
        if self.log.grow_for_next()
            || self.required_census > self.census.capacity()
            || self.required_links > self.seen_links.capacity()
        {
            self.log.grow();
            grow_to(&mut self.census, self.required_census);
            grow_to(&mut self.seen_links, self.required_links);
        }
        let _ = self.roster.reserve(self.roster.required());
        self.carrier.grow();
        let capacity = self
            .required_links
            .max(collector_primitives::country_slots::census_rows(0));
        if reserve_to(&mut self.seen_link_index, capacity).is_err() {
            return;
        }
        self.seen_link_index.resize(capacity, usize::MAX);
        self.seen_link_index.fill(usize::MAX);
        self.update_capacity_charge();
    }

    pub fn presize_countries(&mut self) {
        collector_primitives::country_slots::reserve_census(&mut self.census);
        if collector_primitives::country_slots::reserve_census(&mut self.seen_links) {
            let capacity = self
                .required_links
                .max(collector_primitives::country_slots::census_rows(0));
            if reserve_to(&mut self.seen_link_index, capacity).is_err() {
                return;
            }
            self.seen_link_index.resize(capacity, usize::MAX);
            self.seen_link_index.fill(usize::MAX);
        }
        self.carrier.presize(crate::sizing::carrier_demand());
        self.update_capacity_charge();
    }

    pub(super) fn update_capacity_charge(&mut self) {
        use collector_primitives::raw_memory::{Capacity, vector_bytes};
        let shard_bytes: u64 = self.shards.iter().map(AirBasesShard::allocated_bytes).sum();
        self.capacity_charge.set(Capacity {
            auxiliary_vectors: vector_bytes(&self.census)
                + self.roster.allocated_bytes() as u64
                + vector_bytes(&self.seen_links)
                + vector_bytes(&self.seen_link_index)
                + self.carrier.bytes()
                + self.state_fuel.bytes()
                + shard_bytes,
            ..Default::default()
        });
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AirBasesMemoContext {
    pub owner: usize,
    pub base: usize,
    pub seq: u64,
    pub hour: i32,
    pub force_full: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AirBasesMemoKey {
    pub(super) owner: usize,
    pub(super) base: usize,
    pub(super) game_state: usize,
    pub(super) capacities: [usize; 5],
    pub(super) carrier_capacities: [usize; 10],
    pub(super) carrier_seed: Result<(), &'static str>,
    pub(super) aces_active: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct AirBasesMemoReport {
    pub hit: bool,
    pub eligible: bool,
    pub compared: bool,
    pub installed: bool,
    pub compare_ticks: u64,
    pub restore_ticks: u64,
    pub install_ticks: u64,
}

static AIR_BASES_MEMO_MEMORY: collector_primitives::raw_memory::Tracker =
    collector_primitives::raw_memory::Tracker::new();

#[derive(Debug)]
pub struct AirBasesMemo {
    pub(super) key: Option<AirBasesMemoKey>,
    pub(super) previous: Option<(u64, i32)>,
    pub(super) spans: Vec<collector_raw::raw::Span>,
    pub(super) bytes: Vec<u8>,
    pub(super) has_bulk: bool,
    pub(super) segments: Vec<(u64, usize, u64)>,
    pub(super) bases: Vec<cair_base::Row>,
    pub(super) aces: Vec<cace::Row>,
    pub(super) names: Vec<u8>,
    pub(super) required_names: usize,
    pub(super) registrations: super::fog::RegistrationsMemo,
    pub(super) carrier: carrier::Memo,
    pub(super) decoded: super::DecodedRegistrations,
    pub(super) roster: Vec<Option<engine_native_memory::country_identity::Country>>,
    pub(super) roster_context: Option<([Array; 2], Option<engine_native_memory::country_identity::ReservedCountryObservation>)>,
    pub(super) capacity_charge: collector_primitives::raw_memory::Charge,
}

impl Default for AirBasesMemo {
    fn default() -> Self {
        Self::on_tracker(&AIR_BASES_MEMO_MEMORY)
    }
}

impl AirBasesMemo {
    pub(super) fn on_tracker(tracker: &'static collector_primitives::raw_memory::Tracker) -> Self {
        Self {
            key: None,
            previous: None,
            spans: Vec::new(),
            bytes: Vec::new(),
            has_bulk: false,
            segments: Vec::new(),
            bases: Vec::new(),
            aces: Vec::new(),
            names: Vec::new(),
            required_names: 0,
            registrations: super::fog::RegistrationsMemo::default(),
            carrier: carrier::Memo::default(),
            decoded: super::DecodedRegistrations::default(),
            roster: Vec::new(),
            roster_context: None,
            capacity_charge: collector_primitives::raw_memory::Charge::empty_on(tracker),
        }
    }

    pub fn invalidate(&mut self) {
        self.key = None;
        self.previous = None;
    }

    pub(super) fn capacity(&self) -> collector_primitives::raw_memory::Capacity {
        use collector_primitives::raw_memory::{Capacity, vector_bytes};
        Capacity {
            payload_vectors: vector_bytes(&self.spans)
                + vector_bytes(&self.bytes)
                + self.carrier.bytes().0,
            auxiliary_vectors: vector_bytes(&self.segments)
                + vector_bytes(&self.bases)
                + vector_bytes(&self.aces)
                + vector_bytes(&self.names)
                + self.registrations.capacity_bytes()
                + self.carrier.bytes().1
                + self.decoded.capacity_bytes()
                + vector_bytes(&self.roster),
            ..Capacity::default()
        }
    }

    fn roster_equal(&self, job: &AirBasesJob, base: usize) -> bool {
        let reserved = job.roster.reserved_observation(base, job.game_state);
        match (job.roster.roster(base, job.game_state), self.roster_context) {
            (None, None) => true,
            (Some(roster), Some((arrays, held_reserved))) => {
                arrays == roster.arrays()
                    && held_reserved == reserved
                    && self.roster.as_slice() == roster.slots()
            }
            _ => false,
        }
    }

    fn save_roster(&mut self, job: &AirBasesJob, base: usize) -> bool {
        self.roster.clear();
        self.roster_context = None;
        let Some(roster) = job.roster.roster(base, job.game_state) else {
            return true;
        };
        if reserve_to(&mut self.roster, roster.slots().len()).is_err() {
            return false;
        }
        self.roster.extend_from_slice(roster.slots());
        self.roster_context = Some((
            roster.arrays(),
            job.roster.reserved_observation(base, job.game_state),
        ));
        true
    }

    pub(super) fn segments_equal(&self, segments: &[HeldSegment]) -> bool {
        self.segments.len() == segments.len()
            && self
                .segments
                .iter()
                .zip(segments)
                .all(|(&(handle, pointer, id), segment)| {
                    handle == segment.handle && pointer == segment.pointer && id == segment.id
                })
    }

    pub(super) fn input_equal(&self, log: &RawLog<AIR_BASES_N>) -> bool {
        let aces_active = self.key.is_none_or(|key| key.aces_active);
        !log.overflowed
            && !log
                .fault
                .iter()
                .enumerate()
                .any(|(slot, fault)| *fault && (slot < 2 || aces_active))
            && self.has_bulk == log.has_bulk
            && self.spans == log.spans
            && self.bytes.as_slice() == log.bytes.as_ref()
    }

    pub fn decode(
        &mut self,
        air: &mut Captured,
        fog: &mut super::fog::Captured,
        job: &AirBasesJob,
        ctx: AirBasesMemoContext,
        decode_ticks: &mut [u64; AIR_BASES_N],
    ) -> AirBasesMemoReport {
        let prepared = fog.prepare_decode(job, &mut air.carrier);
        self.decode_prepared(air, fog, job, ctx, decode_ticks, prepared)
    }

    pub(super) fn decode_prepared(
        &mut self,
        air: &mut Captured,
        fog: &mut super::fog::Captured,
        job: &AirBasesJob,
        ctx: AirBasesMemoContext,
        decode_ticks: &mut [u64; AIR_BASES_N],
        prepared: Result<(), &'static str>,
    ) -> AirBasesMemoReport {
        let mut report = AirBasesMemoReport::default();
        air.active[3] = job.aces_active;
        let compared_started = qpc();
        let adjacent = self.previous.is_some_and(|(seq, hour)| {
            seq.checked_add(1) == Some(ctx.seq) && hour.checked_add(1) == Some(ctx.hour)
        });
        if ctx.force_full || !adjacent {
            self.key = None;
        }
        let capacity = air
            .bases_memo_context()
            .zip(fog.registrations_memo_context());
        let carrier_capacities =
            carrier_capacities(&air.carrier, &fog.carrier, &fog.carrier_scratch);
        let key = capacity.map(|(air, fog)| AirBasesMemoKey {
            owner: ctx.owner,
            base: ctx.base,
            game_state: job.game_state,
            capacities: [air[0], air[1], air[2], fog[0], fog[1]],
            carrier_capacities,
            carrier_seed: job.carrier.seed,
            aces_active: job.aces_active,
        });
        report.eligible = prepared.is_ok()
            && key.is_some()
            && job.carrier.seed.is_ok()
            && !job.carrier.log.borrow().overflowed
            && !job.log.overflowed
            && !job
                .log
                .fault
                .iter()
                .enumerate()
                .any(|(slot, fault)| *fault && (slot < 2 || job.aces_active))
            && job.log.spans.iter().all(|span| span.ok);
        if report.eligible && self.key == key {
            report.compared = true;
            report.hit = self.segments_equal(&job.segments)
                && self.input_equal(&job.log)
                && self.carrier.input_equal(&job.carrier.log.borrow())
                && self.roster_equal(job, ctx.base);
        }
        report.compare_ticks = elapsed(compared_started);
        decode_ticks[1] += report.compare_ticks;
        if report.hit {
            let restore_before = decode_ticks.iter().sum::<u64>();
            let started = qpc();
            air.bases.rows[..self.bases.len()].copy_from_slice(&self.bases);
            air.bases.outcome = Outcome::Rows {
                len: self.bases.len(),
            };
            decode_ticks[0] += elapsed(started);
            if job.aces_active {
                let started = qpc();
                air.aces.rows[..self.aces.len()].copy_from_slice(&self.aces);
                air.aces.outcome = Outcome::Rows {
                    len: self.aces.len(),
                };
                air.names.first[..self.names.len()].copy_from_slice(&self.names);
                air.names.len = self.names.len();
                air.names.required = self.required_names;
                decode_ticks[2] += elapsed(started);
            } else {
                air.aces.outcome = SKIPPED;
                air.names.reset();
            }
            air.bases_raw_mode = false;
            let started = qpc();
            fog.restore_registrations_memo(&self.registrations);
            self.carrier.restore(&mut air.carrier, &mut fog.carrier);
            if let Err(reason) = fog.carrier.install_states(&job.state_fuel) {
                fog.fail_registrations_capture(reason);
            }
            decode_ticks[1] += elapsed(started);
            report.restore_ticks = decode_ticks
                .iter()
                .sum::<u64>()
                .saturating_sub(restore_before);
            self.previous = Some((ctx.seq, ctx.hour));
            return report;
        }

        self.key = None;
        air.decode_air_bases_payload(ctx.base, job, decode_ticks);
        let before = self.decoded.counts();
        let reuse = self.decoded.begin(&job.segments);
        let carried = fog.decode_registrations_prepared(
            ctx.base,
            job,
            &air.bases.rows[..air.bases.outcome.len()],
            &mut air.carrier,
            decode_ticks,
            reuse.then_some(&mut self.decoded as &mut dyn cair_base::RegistrationReuse),
            prepared,
        );
        if let Err(reason) = carried {
            air.bases.outcome = Outcome::Unavailable { reason };
        }
        self.decoded.finish();
        let after = self.decoded.counts();
        collector_observers::air_base_carry_changes::record_decoded(
            after.reused - before.reused,
            after.walked - before.walked,
        );
        let install_started = qpc();
        if report.eligible && air.bases_memo_complete() && fog.registrations_memo_complete() {
            if reserve_to(&mut self.spans, job.log.spans.len()).is_err()
                || reserve_to(&mut self.bytes, job.log.bytes.len()).is_err()
                || reserve_to(&mut self.segments, job.segments.len()).is_err()
                || reserve_to(&mut self.bases, air.bases.outcome.len()).is_err()
                || (job.aces_active
                    && (reserve_to(&mut self.aces, air.aces.outcome.len()).is_err()
                        || reserve_to(&mut self.names, air.names.len).is_err()))
            {
                self.invalidate();
                self.capacity_charge.set(self.capacity());
                return report;
            }
            self.spans.clear();
            self.spans.extend_from_slice(&job.log.spans);
            self.bytes.clear();
            self.bytes.extend_from_slice(job.log.bytes.as_ref());
            self.has_bulk = job.log.has_bulk;
            self.segments.clear();
            self.segments
                .extend(job.segments.iter().map(|s| (s.handle, s.pointer, s.id)));
            self.bases.clear();
            self.bases
                .extend_from_slice(&air.bases.rows[..air.bases.outcome.len()]);
            self.aces.clear();
            self.names.clear();
            self.required_names = 0;
            if job.aces_active {
                self.aces
                    .extend_from_slice(&air.aces.rows[..air.aces.outcome.len()]);
                self.names
                    .extend_from_slice(&air.names.first[..air.names.len]);
                self.required_names = air.names.required;
            }
            fog.save_registrations_memo(&mut self.registrations);
            if !self.save_roster(job, ctx.base) {
                self.invalidate();
                self.capacity_charge.set(self.capacity());
                return report;
            }
            if !self.carrier.save(
                &air.carrier,
                &fog.carrier,
                &job.carrier.log.borrow(),
                job.carrier.demand,
            ) {
                self.invalidate();
                self.capacity_charge.set(self.capacity());
                return report;
            }
            self.capacity_charge.set(self.capacity());
            self.key = key;
            self.previous = Some((ctx.seq, ctx.hour));
            report.installed = true;
        } else {
            self.invalidate();
        }
        report.install_ticks = elapsed(install_started);
        decode_ticks[1] += report.install_ticks;
        report
    }
}

impl Captured {
    fn bases_memo_context(&self) -> Option<[usize; 3]> {
        self.bases_raw_mode.then_some([
            self.bases.rows.len(),
            if self.active[3] {
                self.aces.rows.len()
            } else {
                0
            },
            if self.active[3] {
                self.names.first.len()
            } else {
                0
            },
        ])
    }

    fn bases_memo_complete(&self) -> bool {
        matches!(self.bases.outcome, Outcome::Rows { len } if len <= self.bases.rows.len())
            && (!self.active[3]
                || (matches!(self.aces.outcome, Outcome::Rows { .. })
                    && self.names.required >= self.names.len
                    && valid_names(
                        self.aces.outcome,
                        &self.aces.rows,
                        &self.names.first,
                        self.names.len,
                    )))
    }
}

fn carrier_capacities(
    bases: &carrier::Bases,
    registrations: &carrier::Registrations,
    scratch: &carrier::Scratch,
) -> [usize; 10] {
    let bases = bases.capacity();
    let registrations = registrations.capacity();
    let scratch = scratch.capacity();
    [
        bases[0],
        bases[1],
        bases[2],
        registrations[0],
        registrations[1],
        scratch[0],
        scratch[1],
        scratch[2],
        scratch[3],
        scratch[4],
    ]
}

#[derive(Debug, Default, Clone, Copy)]
pub struct AirBasesCopyReport {
    pub raw_ok: bool,
    pub copy_ticks: [u64; AIR_BASES_N],
}

#[derive(Debug, Clone, Copy)]
pub struct AirBasesCopyContext {
    pub base: usize,
    pub game_state: usize,
    pub hour: i32,
    pub force_full: bool,
}

fn bases_pool_u64(log: &RawLog<AIR_BASES_N>, start: usize) -> u64 {
    u64::from_le_bytes(log.bytes[start..start + 8].try_into().unwrap())
}

pub(super) fn bases_pool_u32(log: &RawLog<AIR_BASES_N>, start: usize) -> u32 {
    u32::from_le_bytes(log.bytes[start..start + 4].try_into().unwrap())
}

#[derive(Clone, Copy)]
struct BaseVtables {
    air_base: Option<u64>,
    state: Option<u64>,
    province: Option<u64>,
}

impl BaseVtables {
    fn resolve(base: usize) -> Self {
        Self {
            air_base: engine_sites::at(base, engine_native_parts::cair_base_layout::VTABLE_RVA)
                .map(|v| v as u64),
            state: engine_sites::at(base, cstate::VTABLE_RVA).map(|v| v as u64),
            province: engine_sites::at(base, cprovince::VTABLE_RVA).map(|v| v as u64),
        }
    }
}

fn base_identity(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    vtables: BaseVtables,
    pointer: usize,
) -> (bool, u64) {
    let identity = bspan(log, memory, Some(pointer), 16, BASE_VECTORS_MASK);
    match (identity, vtables.air_base) {
        (Some(start), Some(expected)) => {
            let handle = bases_pool_u64(log, start + 8);
            (bases_pool_u64(log, start) == expected && handle != 0, handle)
        }
        _ => (false, 0),
    }
}

pub(super) fn bspan(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    addr: Option<usize>,
    len: usize,
    mask: u32,
) -> Option<usize> {
    log.take(memory, addr?, len, mask)
}

fn bases_link(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    links: &Array,
    countries: u32,
    raw: u32,
    mask: u32,
) -> Option<u32> {
    if raw == 0 || raw >= links.count {
        return None;
    }
    let offset = (raw as usize).checked_mul(4)?;
    let start = bspan(log, memory, links.data.checked_add(offset), 4, mask)?;
    let slot = bases_pool_u32(log, start);
    if slot == 0 || slot >= countries {
        return None;
    }
    Some(slot)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the census walk writes the log, census, roster and both required counts separately"
)]
fn copy_air_bases_census(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    census: &mut Vec<(usize, u32)>,
    roster: &mut ccountry::RosterSnapshot,
    required: [&mut usize; 2],
    mask: u32,
) -> Option<(Array, u32)> {
    let [required_census, required_links] = required;
    roster.clear();
    if let Some(authenticated) = memory.authenticated_countries(base, game_state)
        && authenticated.slots().len() == authenticated.arrays()[0].count as usize
    {
        let [countries, links] = authenticated.arrays();
        if countries.count < 2 || links.count == 0 {
            return None;
        }
        *required_census = countries.count as usize - 1;
        *required_links = links.count as usize;
        if reserve_to(census, *required_census).is_err()
            || roster.reserve(authenticated.slots().len()).is_err()
        {
            return None;
        }
        if roster.capture(authenticated, base, game_state) {
            if let Some(root) = memory.authenticated_reserved_country_observation(base, game_state)
            {
                roster.capture_reserved_observation(base, game_state, root);
            }
            for (slot, country) in authenticated.slots().iter().copied().enumerate().skip(1) {
                let Some(country) =
                    country.filter(|country| country.canonical_slot as usize == slot)
                else {
                    continue;
                };
                if census.len() == census.capacity() {
                    log.overflowed = true;
                    return None;
                }
                census.push((country.pointer, slot as u32));
            }
            return Some((links, countries.count));
        }
    }
    let countries_start = bspan(
        log,
        memory,
        game_state.checked_add(cgame_state::COUNTRIES),
        16,
        mask,
    )?;
    let links_start = bspan(
        log,
        memory,
        game_state.checked_add(cgame_state::COUNTRY_LINKS),
        16,
        mask,
    )?;
    let mut raw = [0u8; 16];
    raw.copy_from_slice(&log.bytes[countries_start..countries_start + 16]);
    let countries = Array::from_header(raw, 8)?;
    raw.copy_from_slice(&log.bytes[links_start..links_start + 16]);
    let links = Array::from_header(raw, 4)?;
    if countries.count < 2 || links.count == 0 {
        return None;
    }
    *required_census = countries.count as usize - 1;
    *required_links = links.count as usize;
    if reserve_to(census, *required_census).is_err() {
        return None;
    }
    let vtable = engine_sites::at(base, ccountry::VTABLE_RVA)? as u64;
    let mut reserved = false;
    for slot in 1..countries.count {
        let pointer_addr = (slot as usize)
            .checked_mul(8)
            .and_then(|offset| countries.data.checked_add(offset));
        let Some(pointer_start) = bspan(log, memory, pointer_addr, 8, mask) else {
            continue;
        };
        let pointer = match usize::try_from(bases_pool_u64(log, pointer_start))
            .ok()
            .filter(|&pointer| pointer != 0)
        {
            Some(pointer) => pointer,
            None => continue,
        };
        let vtable_start = bspan(log, memory, Some(pointer), 8, mask);
        let id_start = bspan(log, memory, pointer.checked_add(ccountry::ID), 4, mask);
        let (Some(vtable_start), Some(id_start)) = (vtable_start, id_start) else {
            continue;
        };
        if bases_pool_u64(log, vtable_start) != vtable {
            continue;
        }
        let id = bases_pool_u32(log, id_start);
        if id == 0 {
            bases_link(log, memory, &links, countries.count, slot, mask);
            if !reserved {
                reserved = true;
                stage_reserved_country(log, memory, &countries, vtable, mask);
            }
            continue;
        }
        let canonical = bases_link(log, memory, &links, countries.count, id, mask);
        let slot_link = bases_link(log, memory, &links, countries.count, slot, mask);
        let (Some(canonical), Some(slot_link)) = (canonical, slot_link) else {
            continue;
        };
        if slot_link != canonical {
            continue;
        }
        let check = bases_link(log, memory, &links, countries.count, canonical, mask);
        if check != Some(canonical) {
            continue;
        }
        let canonical_addr = (canonical as usize)
            .checked_mul(8)
            .and_then(|offset| countries.data.checked_add(offset));
        let canonical_pointer = bspan(log, memory, canonical_addr, 8, mask);
        let Some(canonical_pointer) = canonical_pointer else {
            continue;
        };
        if bases_pool_u64(log, canonical_pointer) != pointer as u64 {
            continue;
        }
        if slot != canonical {
            continue;
        }
        if census.len() == census.capacity() {
            log.overflowed = true;
            return None;
        }
        census.push((pointer, slot));
    }
    Some((links, countries.count))
}

fn stage_reserved_country(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    countries: &Array,
    vtable: u64,
    mask: u32,
) {
    let Some(start) = bspan(log, memory, countries.element(0, 8), 8, mask) else {
        return;
    };
    let Some(root) = usize::try_from(bases_pool_u64(log, start))
        .ok()
        .filter(|&root| root != 0)
    else {
        return;
    };
    let Some(start) = bspan(log, memory, Some(root), 8, mask) else {
        return;
    };
    if bases_pool_u64(log, start) == vtable {
        bspan(log, memory, root.checked_add(ccountry::ID), 4, mask);
    }
}

pub(super) fn resolve_link(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    links: &Array,
    seen: &mut Vec<(u32, u32)>,
    index: &mut [usize],
    countries: u32,
    raw: u32,
) -> Option<u32> {
    let bucket = (!index.is_empty()).then(|| raw as usize % index.len());
    if let Some(bucket) = bucket
        && let Some(&(key, slot)) = seen.get(index[bucket])
        && key == raw
    {
        return Some(slot);
    }
    if bucket.is_none_or(|bucket| index[bucket] != usize::MAX)
        && let Some(position) = seen.iter().position(|(key, _)| *key == raw)
    {
        if let Some(bucket) = bucket {
            index[bucket] = position;
        }
        return Some(seen[position].1);
    }
    if raw == 0 || raw >= links.count {
        return None;
    }
    let offset = (raw as usize).checked_mul(4)?;
    let start = bspan(
        log,
        memory,
        links.data.checked_add(offset),
        4,
        AIR_REGISTRATIONS_MASK,
    )?;
    let slot = bases_pool_u32(log, start);
    if slot >= countries {
        return None;
    }
    if seen.len() == seen.capacity() && allocation::reserve(seen, 1).is_err() {
        return None;
    }
    let position = seen.len();
    seen.push((raw, slot));
    if let Some(bucket) = bucket {
        index[bucket] = position;
    }
    Some(slot)
}

fn block_word(log: &RawLog<AIR_BASES_N>, start: usize, index: usize) -> Option<usize> {
    let at = start.checked_add(index.checked_mul(8)?)?;
    let bytes = log.bytes.get(at..at.checked_add(8)?)?;
    usize::try_from(u64::from_le_bytes(bytes.try_into().ok()?)).ok()
}

fn copy_air_base_row(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    vtables: BaseVtables,
    pointer: usize,
    state_slot: Option<u32>,
    handle: u64,
) -> Option<cair_base::Row> {
    let host = bspan(
        log,
        memory,
        pointer.checked_add(engine_native_parts::cair_base_layout::HOST_REFERENCE),
        32,
        BASES_MASK,
    )?;
    let state_pointer = usize::try_from(bases_pool_u64(log, host + 8)).ok()?;
    let province_pointer = usize::try_from(bases_pool_u64(log, host + 16)).ok()?;
    let state = if state_pointer == 0 {
        None
    } else {
        let vtable = bspan(log, memory, Some(state_pointer), 8, BASES_MASK)?;
        let expected_state = vtables.state?;
        if bases_pool_u64(log, vtable) != expected_state {
            return None;
        }
        let id = match bspan(
            log,
            memory,
            state_pointer.checked_add(cstate::ID),
            4,
            BASES_MASK,
        ) {
            Some(start) => bases_pool_u32(log, start),
            None => return None,
        };
        Some(id)
    };
    if state != state_slot {
        return None;
    }
    let host_ref = bases_pool_u64(log, host);
    if state.is_none() && host_ref == 0 {
        return None;
    }
    let province = if province_pointer != 0 {
        let vtable = bspan(log, memory, Some(province_pointer), 8, BASES_MASK)?;
        let expected_province = vtables.province?;
        if bases_pool_u64(log, vtable) != expected_province {
            return None;
        }
        let owner = bspan(
            log,
            memory,
            province_pointer.checked_add(cprovince::STATE),
            8,
            BASES_MASK,
        )?;
        if state_pointer != 0 && bases_pool_u64(log, owner) != state_pointer as u64 {
            return None;
        }
        let id = bspan(
            log,
            memory,
            province_pointer.checked_add(cprovince::ID),
            4,
            BASES_MASK,
        )?;
        Some(bases_pool_u32(log, id))
    } else {
        None
    };
    Some(cair_base::Row {
        id: handle,
        state,
        province,
        host: host_ref,
        capacity: i32::from_le_bytes(log.bytes[host + 24..host + 28].try_into().unwrap()),
        kind: i32::from_le_bytes(log.bytes[host + 28..host + 32].try_into().unwrap()),
    })
}

const ACE_BATCH: usize = 64;

const COUNTRY_ACES_FIELDS: [engine_native_memory::memory::RecordField; 1] = [
    engine_native_memory::memory::RecordField {
        source_offset: ccountry::ACES,
        destination_offset: 0,
        len: 16,
    },
];
const COUNTRY_ACES_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
    engine_native_memory::memory::RecordLayout::new(&COUNTRY_ACES_FIELDS, 16)
        .expect("valid country aces record layout");

const ACE_REQUIRED_FIELDS: [engine_native_memory::memory::RecordField; 7] = [
    engine_native_memory::memory::RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 16,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::AIRCRAFT_TYPE_MASK,
        destination_offset: 16,
        len: 4,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::OWNER_COUNTRY,
        destination_offset: 20,
        len: 16,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::NAME,
        destination_offset: 36,
        len: 96,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::ALIVE,
        destination_offset: 132,
        len: 1,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::KILL_TYPE,
        destination_offset: 133,
        len: 4,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::HANDLED,
        destination_offset: 137,
        len: 1,
    },
];
const ACE_REQUIRED_STRIDE: usize = 138;
const ACE_REQUIRED_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
    engine_native_memory::memory::RecordLayout::new(&ACE_REQUIRED_FIELDS, ACE_REQUIRED_STRIDE)
        .expect("valid ace required record layout");

const ACE_PRESENTATION_FIELDS: [engine_native_memory::memory::RecordField; 2] = [
    engine_native_memory::memory::RecordField {
        source_offset: cace::PORTRAIT_GENDER,
        destination_offset: 0,
        len: 8,
    },
    engine_native_memory::memory::RecordField {
        source_offset: cace::TYPE_DEFINITION,
        destination_offset: 8,
        len: 8,
    },
];
const ACE_PRESENTATION_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
    engine_native_memory::memory::RecordLayout::new(&ACE_PRESENTATION_FIELDS, 16)
        .expect("valid ace presentation record layout");

fn copy_air_aces_roster(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    country_pointer: usize,
    slot: u32,
    roster: &Array,
) -> bool {
    if roster.count == 0 {
        return true;
    }
    let Some(expected) = engine_sites::at(base, cace::VTABLE_RVA).map(|v| v as u64) else {
        return false;
    };
    let mut ace_cache: std::collections::HashMap<(usize, usize), usize> =
        std::collections::HashMap::new();
    let mut pointers = [0usize; ACE_BATCH];
    let mut first = 0u32;
    while first < roster.count {
        let chunk = ((roster.count - first) as usize).min(ACE_BATCH);
        let Some(addr) = roster.element(first, 8) else {
            return false;
        };
        let Some((ptr_start, copied_ptrs)) =
            log.take_array_chunk(memory, addr, 8, chunk, AIR_ACES_MASK)
        else {
            return false;
        };
        if log.overflowed {
            return false;
        }
        let mut valid_ptrs = 0usize;
        for i in 0..copied_ptrs {
            let Some(pointer) = usize::try_from(bases_pool_u64(log, ptr_start + i * 8))
                .ok()
                .filter(|&p| p != 0)
            else {
                break;
            };
            pointers[valid_ptrs] = pointer;
            valid_ptrs += 1;
        }
        let mut validation_failed = false;
        let mut full_req = 0usize;
        if valid_ptrs != 0 {
            let Some((req_start, req_completed)) = log.take_records(
                memory,
                engine_native_memory::memory::RecordSources::Pointers(&pointers[..valid_ptrs]),
                &ACE_REQUIRED_LAYOUT,
                AIR_ACES_MASK,
            ) else {
                return false;
            };
            if log.overflowed {
                return false;
            }
            full_req = req_completed / ACE_REQUIRED_FIELDS.len();
            let mut valid_aces = full_req;
            for i in 0..full_req {
                let rec = req_start + i * ACE_REQUIRED_STRIDE;
                if bases_pool_u64(log, rec) != expected
                    || bases_pool_u64(log, rec + 8) == 0
                    || bases_pool_u64(log, rec + 20) != country_pointer as u64
                    || log.bytes[rec + 132] > 1
                    || log.bytes[rec + 137] > 1
                {
                    valid_aces = i;
                    validation_failed = true;
                    break;
                }
            }
            let (pres_start, full_pres) = if valid_aces != 0 {
                match log.take_records(
                    memory,
                    engine_native_memory::memory::RecordSources::Pointers(&pointers[..valid_aces]),
                    &ACE_PRESENTATION_LAYOUT,
                    AIR_ACES_MASK,
                ) {
                    Some((start, completed)) => (start, completed / ACE_PRESENTATION_FIELDS.len()),
                    None => return false,
                }
            } else {
                (0, 0)
            };
            if log.overflowed {
                return false;
            }
            for i in 0..valid_aces {
                let pointer = pointers[i];
                let rec = req_start + i * ACE_REQUIRED_STRIDE;
                let strings = rec + 36;
                let alive = rec + 132;
                let (portrait, selected) = if i < full_pres {
                    let pres = pres_start + i * 16;
                    (Some(pres), Some(pres + 8))
                } else {
                    (None, None)
                };
                if !copy_air_ace_tail(
                    log,
                    memory,
                    base,
                    country_pointer,
                    slot,
                    pointer,
                    strings,
                    alive,
                    portrait,
                    selected,
                    &mut ace_cache,
                ) {
                    return false;
                }
                if log.overflowed {
                    return false;
                }
            }
        }
        if validation_failed || full_req < valid_ptrs || valid_ptrs < chunk || copied_ptrs < chunk {
            return false;
        }
        first += chunk as u32;
    }
    true
}

#[expect(
    clippy::too_many_arguments,
    reason = "batched air-ace tail reuses already-copied span offsets from the required and presentation record batches"
)]
fn copy_air_ace_tail(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    country_pointer: usize,
    slot: u32,
    pointer: usize,
    strings: usize,
    alive: usize,
    batched_portrait: Option<usize>,
    batched_selected: Option<usize>,
    ace_cache: &mut std::collections::HashMap<(usize, usize), usize>,
) -> bool {
    if log.bytes[alive] == 0
        && bspan(
            log,
            memory,
            pointer.checked_add(cace::KILLER_ACE_REFERENCE),
            12,
            AIR_ACES_MASK,
        )
        .is_none()
    {
        return false;
    }
    for index in 0..3 {
        let head = strings + index * 32;
        if !copy_ace_name(log, memory, head) {
            return false;
        }
        if log.overflowed {
            return false;
        }
    }
    let portrait = batched_portrait.or_else(|| {
        bspan(
            log,
            memory,
            pointer.checked_add(cace::PORTRAIT_GENDER),
            8,
            AIR_ACES_MASK,
        )
    });
    let selected = batched_selected.or_else(|| {
        bspan(
            log,
            memory,
            pointer.checked_add(cace::TYPE_DEFINITION),
            8,
            AIR_ACES_MASK,
        )
    });
    if let Some(selected) = selected {
        let definition = bases_pool_u64(log, selected) as usize;
        if definition != 0
            && let Some(addr) = definition.checked_add(cace::TYPE_NAME)
        {
            if !ace_cache.contains_key(&(addr, 32))
                && let Some(head) = bspan(log, memory, Some(addr), 32, AIR_ACES_MASK)
            {
                let _ = engine_allocation::advisory(|| {
                    engine_allocation::reserve_map(ace_cache, 1)
                })
                .map(|()| ace_cache.insert((addr, 32), head));
                copy_ace_name(log, memory, head);
            }
        }
    }
    if let Some(portrait) = portrait {
        let gender = log.bytes[portrait];
        let index = i32::from_le_bytes(log.bytes[portrait + 4..portrait + 8].try_into().unwrap());
        let staged = AcePresentationMemory {
            memory,
            log: std::cell::RefCell::new(log),
            cache: std::cell::RefCell::new(ace_cache),
        };
        if let Ok(names) = cace::portrait_sources(
            &staged,
            base,
            engine_native_memory::country_identity::Country {
                pointer: country_pointer,
                canonical_slot: slot,
                id: slot,
            },
            gender,
            index,
        ) {
            for name in names.into_iter().flatten() {
                if let Some((address, len)) = name.heap_payload() {
                    let mut cache = staged.cache.borrow_mut();
                    if !cache.contains_key(&(address, len)) {
                        let mut log = staged.log.borrow_mut();
                        if let Some(start) =
                            bspan(&mut log, memory, Some(address), len, AIR_ACES_MASK)
                        {
                            let _ = engine_allocation::advisory(|| {
                                engine_allocation::reserve_map(&mut cache, 1)
                            })
                            .map(|()| cache.insert((address, len), start));
                        }
                    }
                }
            }
        }
    }
    !log.overflowed
}

struct AcePresentationMemory<'a, M> {
    memory: &'a M,
    log: std::cell::RefCell<&'a mut RawLog<AIR_BASES_N>>,
    cache: std::cell::RefCell<&'a mut std::collections::HashMap<(usize, usize), usize>>,
}
impl<M: Memory> Memory for AcePresentationMemory<'_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        let len = destination.len();
        if let Some(&start) = self.cache.borrow().get(&(address, len)) {
            let log = self.log.borrow();
            destination.copy_from_slice(&log.bytes[start..start + len]);
            return true;
        }
        let mut log = self.log.borrow_mut();
        let Some(start) = bspan(
            &mut log,
            self.memory,
            Some(address),
            len,
            AIR_ACES_MASK,
        ) else {
            return false;
        };
        let mut cache = self.cache.borrow_mut();
        let _ = engine_allocation::advisory(|| engine_allocation::reserve_map(&mut cache, 1))
            .map(|()| cache.insert((address, len), start));
        destination.copy_from_slice(&log.bytes[start..start + len]);
        true
    }
}

fn copy_ace_name(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    head: usize,
) -> bool {
    let header = &log.bytes[head..head + 32];
    let len = u64::from_le_bytes(
        header[msvc_string::LENGTH..msvc_string::LENGTH + 8]
            .try_into()
            .unwrap(),
    );
    let capacity = u64::from_le_bytes(
        header[msvc_string::CAPACITY..msvc_string::CAPACITY + 8]
            .try_into()
            .unwrap(),
    );
    if len > capacity || capacity < msvc_string::INLINE_CAPACITY {
        return false;
    }
    let len = match usize::try_from(len) {
        Ok(len) => len,
        Err(_) => return false,
    };
    if capacity == msvc_string::INLINE_CAPACITY {
        if header.get(len) != Some(&0) {
            return false;
        }
        return true;
    }
    let source = match usize::try_from(u64::from_le_bytes(
        header[msvc_string::DATA..msvc_string::DATA + 8]
            .try_into()
            .unwrap(),
    ))
    .ok()
    .filter(|&source| source != 0)
    {
        Some(source) => source,
        None => return false,
    };
    if source.checked_add(len).is_none() {
        return false;
    }
    if bspan(log, memory, source.checked_add(len), 1, AIR_ACES_MASK).is_none() {
        return false;
    }
    if len == 0 {
        return true;
    }
    if bspan(log, memory, Some(source), len, AIR_ACES_MASK).is_none() {
        return false;
    }
    true
}

#[derive(Clone, Copy, Default)]
struct Planned {
    slot: u32,
    container: usize,
    vtable: usize,
    span: usize,
}

enum ChunkWords {
    Planned(std::ops::Range<usize>),
    Taken { start: usize, copied: usize },
}

struct SlotPass<'a> {
    run: crate::air_base_changes::SlotRun,
    report: &'a mut crate::air_base_changes::SlotReport,
}

#[derive(Default)]
struct DenseSnapshot {
    header: Option<Array>,
    block: Option<usize>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "the dense plan reads its containers and links and fills the seen index, plan and snapshot separately"
)]
fn copy_dense_plan(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    image: usize,
    pointer: usize,
    containers: &Array,
    links: &Array,
    countries: u32,
    seen: &mut Vec<(u32, u32)>,
    seen_index: &mut [usize],
    plan: &mut [Planned; cair_base::DENSE_BOUND],
    snapshot: &mut DenseSnapshot,
) -> Result<usize, cair_base::DenseRefusal> {
    use cair_base::DenseRefusal as Refusal;
    let header = bspan(
        log,
        memory,
        pointer.checked_add(cair_base::REGISTERED_CONTAINERS),
        16,
        AIR_REGISTRATIONS_MASK,
    )
    .ok_or(Refusal::Header)?;
    let mut raw = [0u8; 16];
    raw.copy_from_slice(&log.bytes[header..header + 16]);
    let dense = Array::from_header(raw, 8).ok_or(Refusal::Header)?;
    snapshot.header = Some(dense);
    if dense.count > containers.count {
        return Err(Refusal::LongerThanSlots);
    }
    let len = dense.count as usize;
    if len > cair_base::DENSE_BOUND {
        return Err(Refusal::OverBound);
    }
    let block = if len == 0 {
        0
    } else {
        bspan(
            log,
            memory,
            Some(dense.data),
            len * 8,
            AIR_REGISTRATIONS_MASK,
        )
        .ok_or(Refusal::Header)?
    };
    snapshot.block = Some(block);
    let expected =
        engine_sites::at(image, ccountry_air_container::VTABLE_RVA).ok_or(Refusal::Container)? as u64;
    for index in 0..len {
        let container = block_word(log, block, index)
            .filter(|&pointer| pointer != 0)
            .ok_or(Refusal::Entry)?;
        if plan[..index]
            .iter()
            .any(|entry| entry.container == container)
        {
            return Err(Refusal::Entry);
        }
        let vtable = bspan(log, memory, Some(container), 8, AIR_REGISTRATIONS_MASK)
            .ok_or(Refusal::Container)?;
        if bases_pool_u64(log, vtable) != expected {
            return Err(Refusal::Container);
        }
        let span = bspan(
            log,
            memory,
            container.checked_add(ccountry_air_container::COUNTRY),
            cair_base::CONTAINER_SPAN,
            AIR_REGISTRATIONS_MASK,
        )
        .ok_or(Refusal::Container)?;
        let country = bases_pool_u32(log, span);
        let slot = if country == 0 {
            0
        } else {
            resolve_link(log, memory, links, seen, seen_index, countries, country)
                .ok_or(Refusal::Country)?
        };
        if log.overflowed {
            return Err(Refusal::Country);
        }
        if slot >= containers.count {
            return Err(Refusal::SlotRange);
        }
        if plan[..index].iter().any(|entry| entry.slot == slot) {
            return Err(Refusal::SharedSlot);
        }
        let word = bspan(
            log,
            memory,
            containers.element(slot, 8),
            8,
            AIR_REGISTRATIONS_MASK,
        )
        .ok_or(Refusal::Stale)?;
        if bases_pool_u64(log, word) != container as u64 {
            return Err(Refusal::Stale);
        }
        plan[index] = Planned {
            slot,
            container,
            vtable,
            span,
        };
    }
    plan[..len].sort_unstable_by_key(|entry| entry.slot);
    Ok(len)
}

fn snapshot_state_countries(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl Memory,
    pointer: usize,
    snapshot: &mut DenseSnapshot,
) {
    if snapshot.header.is_none() {
        let Some(start) = bspan(
            log,
            memory,
            pointer.checked_add(cair_base::REGISTERED_CONTAINERS),
            16,
            0,
        ) else {
            return;
        };
        let mut raw = [0; 16];
        raw.copy_from_slice(&log.bytes[start..start + 16]);
        snapshot.header = Array::from_header(raw, 8);
    }
    let Some(dense) = snapshot.header else {
        return;
    };
    if snapshot.block.is_none() {
        snapshot.block = if dense.count == 0 {
            Some(0)
        } else {
            (dense.count as usize)
                .checked_mul(8)
                .and_then(|len| bspan(log, memory, Some(dense.data), len, 0))
        };
    }
}

struct CarryPass<'a> {
    run: CarryRun,
    store: Option<&'a mut super::RegistrationStore>,
    reached: &'a mut Reached,
    segments: &'a mut Vec<HeldSegment>,
    work: &'a mut collector_observers::air_base_carry_changes::Work,
}

impl CarryPass<'_> {
    fn segment(
        &mut self,
        handle: u64,
        pointer: usize,
        id: u64,
        carried_raw: Option<std::sync::Arc<super::registration_store::CarriedRaw>>,
    ) {
        if allocation::advisory(|| allocation::reserve(self.segments, 1)).is_ok() {
            self.segments.push(HeldSegment {
                handle,
                pointer,
                id,
                carried_raw,
            });
        }
    }

    fn carry_row(
        &mut self,
        log: &mut RawLog<AIR_BASES_N>,
        pointer: usize,
        slot: (usize, u32),
    ) -> Option<(u64, (u64, u64), cair_base::Row)> {
        let changes = self.run.changes;
        let held = self
            .store
            .as_deref_mut()?
            .census
            .row(pointer, slot, |handle| changes.sequence(handle))?;
        let carried = (held.handle, held.certificate, held.row);
        log.splice(held.spans, held.bytes).then_some(carried)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one held row keeps its source, slot, handle and certificate beside the row"
    )]
    fn hold_row(
        &mut self,
        log: &RawLog<AIR_BASES_N>,
        from: (usize, usize),
        pointer: usize,
        slot: (usize, u32),
        handle: u64,
        certificate: Option<(u64, u64)>,
        row: cair_base::Row,
    ) {
        if let Some(store) = self.store.as_deref_mut() {
            let fresh = super::census_store::Fresh {
                spans: &log.spans[from.0..],
                bytes: &log.bytes[from.1..],
                start: from.1,
            };
            store
                .census
                .hold_row(pointer, slot, handle, certificate, row, &fresh);
        }
    }
}

const SLOT_BATCH: usize = 64;

fn take_slots(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    slots: Array,
) -> usize {
    let mut copied = 0;
    while copied < slots.count as usize {
        let chunk = (slots.count as usize - copied).min(SLOT_BATCH);
        let Some(address) = slots.element(copied as u32, 8) else {
            break;
        };
        match log.take_array_entries(memory, address, 8, chunk, BASE_VECTORS_MASK) {
            Some((_, done)) => {
                copied += done;
                if done != chunk {
                    break;
                }
            }
            None => break,
        }
    }
    copied
}

#[expect(
    clippy::too_many_arguments,
    reason = "one registration walk fills the seen index, demand, carrier, slot and carry passes separately"
)]
fn registrations(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    handle: u64,
    certificate: Option<(u64, u64)>,
    pointer: usize,
    host: bool,
    links: &Array,
    countries: u32,
    seen: &mut Vec<(u32, u32)>,
    seen_index: &mut [usize],
    demand: &mut Option<[usize; 2]>,
    carrier: &mut Option<cair_base::CarrierCapture<'_, impl Memory>>,
    slots: &mut SlotPass<'_>,
    carry: &mut CarryPass<'_>,
) -> bool {
    use collector_observers::air_base_carry_changes::Work;
    let started = qpc();
    carry.reached.clear();
    let Some(store) = carry.store.as_deref_mut().filter(|_| !host) else {
        let mut _pools_name_base = true;
        let read = copy_air_base_registrations(
            log,
            memory,
            base,
            pointer,
            &mut DenseSnapshot::default(),
            links,
            countries,
            seen,
            seen_index,
            demand,
            carrier,
            slots,
            carry.reached,
            None,
            &mut _pools_name_base,
        );
        carry.work.note(Work::UNCARRIED, started);
        return read;
    };
    store.visit();
    let planned = slots.run.dense;
    if let Some(held) = store.carryable(handle, pointer, certificate, planned) {
        let (rows, segment, raw) = (held.demand, held.segment, held.raw);
        let resolved = held.links.iter().all(|&(country, slot)| {
            resolve_link(log, memory, links, seen, seen_index, countries, country) == Some(slot)
                && !log.overflowed
        });
        if resolved {
            *demand = demand.and_then(|[read, wings]| {
                Some([read.checked_add(rows[0])?, wings.checked_add(rows[1])?])
            });
            store.carried();
            carry.segment(handle, pointer, segment, Some(raw));
            carry.work.note(Work::CARRIED, started);
            return true;
        }
        if log.overflowed {
            carry.work.note(Work::CARRIED, started);
            return false;
        }
    }
    let (spans, bytes, before) = (log.spans.len(), log.bytes.len(), *demand);
    let mut dense_snapshot = DenseSnapshot::default();
    let mut pools_name_base = true;
    if !copy_air_base_registrations(
        log,
        memory,
        base,
        pointer,
        &mut dense_snapshot,
        links,
        countries,
        seen,
        seen_index,
        demand,
        carrier,
        slots,
        carry.reached,
        Some(handle),
        &mut pools_name_base,
    ) {
        carry.work.note(Work::FRESH, started);
        return false;
    }
    let certificate = certificate.filter(|_| pools_name_base);
    if certificate.is_some() {
        snapshot_state_countries(log, memory, pointer, &mut dense_snapshot);
    }
    let read = before
        .zip(*demand)
        .map(|([rows, wings], [after_rows, after_wings])| [after_rows - rows, after_wings - wings]);
    if let Some(read) = read
        && !carry.reached.lost
    {
        let fresh = super::registration_store::Fresh {
            spans: &log.spans[spans..],
            bytes: &log.bytes[bytes..],
            start: bytes,
            links: &carry.reached.links,
            demand: read,
            link_table: links.data..links.data + links.count as usize * 4,
            containers: &carry.reached.containers,
            wings: &carry.reached.wings,
        };
        store.hold(handle, pointer, certificate, planned, &fresh);
        if let Some((segment, raw)) = store.segment_with_raw(handle) {
            carry.segment(handle, pointer, segment, Some(raw));
        }
    }
    carry.work.note(Work::FRESH, started);
    true
}

#[expect(
    clippy::too_many_arguments,
    reason = "the registration copy fills the dense snapshot, seen index, demand, carrier, slots and reach separately"
)]
fn copy_air_base_registrations(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    pointer: usize,
    dense_snapshot: &mut DenseSnapshot,
    links: &Array,
    countries: u32,
    seen: &mut Vec<(u32, u32)>,
    seen_index: &mut [usize],
    demand: &mut Option<[usize; 2]>,
    carrier: &mut Option<cair_base::CarrierCapture<'_, impl Memory>>,
    slots: &mut SlotPass<'_>,
    reached: &mut Reached,
    expected_base_handle: Option<u64>,
    pools_name_base: &mut bool,
) -> bool {
    let header = match bspan(
        log,
        memory,
        pointer.checked_add(cair_base::COUNTRY_CONTAINERS),
        16,
        AIR_REGISTRATIONS_MASK,
    ) {
        Some(start) => start,
        None => return false,
    };
    let mut raw = [0u8; 16];
    raw.copy_from_slice(&log.bytes[header..header + 16]);
    let containers = match Array::from_header(raw, 8) {
        Some(array) => array,
        None => return false,
    };
    if let Some(carrier) = carrier.as_mut() {
        carrier.indexed_header(containers.count);
    }
    let expected_pool = match engine_sites::at(base, cair_wing_pool::VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return false,
    };
    let expected_primary = match engine_sites::at(base, engine_native_parts::cair_wing_layout::VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return false,
    };
    let expected_secondary = match engine_sites::at(base, engine_native_parts::cair_wing_layout::SECONDARY_VTABLE_RVA)
    {
        Some(expected) => expected as u64,
        None => return false,
    };
    let expected_container = match engine_sites::at(base, ccountry_air_container::VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return false,
    };
    let mut plan = [Planned::default(); cair_base::DENSE_BOUND];
    let planned = if slots.run.dense {
        match copy_dense_plan(
            log,
            memory,
            base,
            pointer,
            &containers,
            links,
            countries,
            seen,
            seen_index,
            &mut plan,
            dense_snapshot,
        ) {
            Ok(len) => Some(len),
            Err(refusal) => {
                slots.report.refusals[refusal as usize] += 1;
                None
            }
        }
    } else {
        None
    };
    if log.overflowed {
        return false;
    }
    match planned {
        Some(_) => slots.report.dense += 1,
        None => slots.report.full += 1,
    }
    let mut next_planned = 0;
    for chunk_first in (0..containers.count).step_by(REG_MIRROR_BATCH) {
        let count = ((containers.count - chunk_first) as usize).min(REG_MIRROR_BATCH);
        let container_chunk = match planned {
            Some(len) => {
                let end = chunk_first + count as u32;
                let first = next_planned;
                while plan[..len]
                    .get(next_planned)
                    .is_some_and(|entry| entry.slot < end)
                {
                    next_planned += 1;
                }
                if first == next_planned {
                    continue;
                }
                ChunkWords::Planned(first..next_planned)
            }
            None => {
                let Some(address) = containers.element(chunk_first, 8) else {
                    return false;
                };
                match log.take_array_chunk(memory, address, 8, count, AIR_REGISTRATIONS_MASK) {
                    Some((start, copied)) => ChunkWords::Taken { start, copied },
                    None => return false,
                }
            }
        };
        for offset in 0..count {
            let slot = chunk_first + offset as u32;
            let (container, listed) = match &container_chunk {
                ChunkWords::Planned(listed) => {
                    match plan[listed.clone()].iter().find(|entry| entry.slot == slot) {
                        Some(entry) => (entry.container, Some(*entry)),
                        None => continue,
                    }
                }
                ChunkWords::Taken { start, copied } => {
                    if offset >= *copied {
                        return false;
                    }
                    match usize::try_from(bases_pool_u64(log, start + offset * 8))
                        .ok()
                        .filter(|&pointer| pointer != 0)
                    {
                        Some(container) => (container, None),
                        None => continue,
                    }
                }
            };
            let vtable = match listed {
                Some(entry) => entry.vtable,
                None => match bspan(log, memory, Some(container), 8, AIR_REGISTRATIONS_MASK) {
                    Some(start) => start,
                    None => return false,
                },
            };
            if bases_pool_u64(log, vtable) != expected_container {
                return false;
            }
            let span = match listed {
                Some(entry) => entry.span,
                None => match bspan(
                    log,
                    memory,
                    container.checked_add(ccountry_air_container::COUNTRY),
                    cair_base::CONTAINER_SPAN,
                    AIR_REGISTRATIONS_MASK,
                ) {
                    Some(start) => start,
                    None => return false,
                },
            };
            let country = bases_pool_u32(log, span);
            reached.container(container);
            let mut words = [0u8; cair_base::CONTAINER_SPAN];
            words.copy_from_slice(&log.bytes[span..span + cair_base::CONTAINER_SPAN]);
            let (_, fuel) = cair_base::container_span_words(&words);
            if slot == 0 {
                if country != 0 {
                    match resolve_link(log, memory, links, seen, seen_index, countries, country) {
                        Some(0) => {}
                        _ => return false,
                    }
                    if log.overflowed {
                        return false;
                    }
                }
            } else {
                match resolve_link(log, memory, links, seen, seen_index, countries, country) {
                    Some(canonical) if canonical == slot => {}
                    _ => return false,
                }
                if log.overflowed {
                    return false;
                }
            }
            if country != 0 {
                reached.link(country, slot);
            }
            if let Some(carrier) = carrier.as_mut() {
                carrier.indexed_container(country, slot, container);
                carrier.begin_registration(fuel);
            }
            let pools_header = match bspan(
                log,
                memory,
                container.checked_add(ccountry_air_container::POOLS),
                16,
                AIR_REGISTRATIONS_MASK,
            ) {
                Some(start) => start,
                None => return false,
            };
            raw.copy_from_slice(&log.bytes[pools_header..pools_header + 16]);
            let pools = match Array::from_header(raw, 8) {
                Some(array) => array,
                None => return false,
            };
            if let Some(carrier) = carrier.as_mut() {
                carrier.registration_header(pools.count);
            }
            let mut registration_wings = Some(0usize);
            *demand = demand.and_then(|[rows, wings]| Some([rows.checked_add(1)?, wings]));
            let mut pool_first = 0u32;
            while pool_first < pools.count {
                let chunk = ((pools.count - pool_first) as usize).min(REG_MIRROR_BATCH);
                let first_address = pools.element(pool_first, 8);
                let block = match bspan(
                    log,
                    memory,
                    first_address,
                    chunk * 8,
                    AIR_REGISTRATIONS_MASK,
                ) {
                    Some(start) => start,
                    None => return false,
                };
                let mut pool_pointers = [0_usize; REG_MIRROR_BATCH];
                let mut valid_pools = 0_usize;
                for index in 0..chunk {
                    let Some(pointer) = block_word(log, block, index) else {
                        break;
                    };
                    if pointer == 0 {
                        break;
                    }
                    pool_pointers[index] = pointer;
                    valid_pools += 1;
                }
                const POOL_REG_FIELDS: [engine_native_memory::memory::RecordField; 2] = [
                    engine_native_memory::memory::RecordField {
                        source_offset: 0,
                        destination_offset: 0,
                        len: 8,
                    },
                    engine_native_memory::memory::RecordField {
                        source_offset: engine_native_parts::cair_wing_pool::WINGS,
                        destination_offset: 8,
                        len: 16,
                    },
                ];
                const POOL_REG_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
                    match engine_native_memory::memory::RecordLayout::new(&POOL_REG_FIELDS, 24) {
                        Some(layout) => layout,
                        None => unreachable!(),
                    };
                const POOL_REG_WITH_REF_FIELDS: [engine_native_memory::memory::RecordField; 3] = [
                    engine_native_memory::memory::RecordField {
                        source_offset: 0,
                        destination_offset: 0,
                        len: 8,
                    },
                    engine_native_memory::memory::RecordField {
                        source_offset: engine_native_parts::cair_wing_pool::WINGS,
                        destination_offset: 8,
                        len: 16,
                    },
                    engine_native_memory::memory::RecordField {
                        source_offset: engine_native_parts::cair_wing_pool::AIR_BASE_REFERENCE,
                        destination_offset: 24,
                        len: 8,
                    },
                ];
                const POOL_REG_WITH_REF_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
                    match engine_native_memory::memory::RecordLayout::new(
                        &POOL_REG_WITH_REF_FIELDS,
                        32,
                    ) {
                        Some(layout) => layout,
                        None => unreachable!(),
                    };
                let mut pool_fields = [(0_usize, 0_usize, None::<usize>); REG_MIRROR_BATCH];
                let mut complete_pools = 0_usize;
                if valid_pools > 0 {
                    if expected_base_handle.is_some() {
                        if let Some((start, completed)) = log.take_records(
                            memory,
                            engine_native_memory::memory::RecordSources::Pointers(
                                &pool_pointers[..valid_pools],
                            ),
                            &POOL_REG_WITH_REF_LAYOUT,
                            AIR_REGISTRATIONS_MASK,
                        ) {
                            let full = completed / 3;
                            for i in 0..full {
                                let row_start = start + i * 32;
                                pool_fields[i] = (row_start, row_start + 8, Some(row_start + 24));
                            }
                            complete_pools = full;
                            if completed % 3 == 2 && full < valid_pools {
                                let row_start = start + full * 32;
                                pool_fields[full] = (row_start, row_start + 8, None);
                                *pools_name_base = false;
                                complete_pools = full + 1;
                            }
                        } else if !log.overflowed {
                            for (i, &pointer) in pool_pointers[..valid_pools].iter().enumerate() {
                                let Some(pool_vtable) =
                                    bspan(log, memory, Some(pointer), 8, AIR_REGISTRATIONS_MASK)
                                else {
                                    break;
                                };
                                let Some(wings) = bspan(
                                    log,
                                    memory,
                                    pointer.checked_add(engine_native_parts::cair_wing_pool::WINGS),
                                    16,
                                    AIR_REGISTRATIONS_MASK,
                                ) else {
                                    break;
                                };
                                let base_ref = pointer
                                    .checked_add(
                                        engine_native_parts::cair_wing_pool::AIR_BASE_REFERENCE,
                                    )
                                    .and_then(|at| engine_native_memory::read::<u64>(memory, at));
                                if base_ref != expected_base_handle {
                                    *pools_name_base = false;
                                }
                                pool_fields[i] = (pool_vtable, wings, None);
                                complete_pools += 1;
                            }
                        }
                    } else if let Some((start, completed)) = log.take_records(
                        memory,
                        engine_native_memory::memory::RecordSources::Pointers(
                            &pool_pointers[..valid_pools],
                        ),
                        &POOL_REG_LAYOUT,
                        AIR_REGISTRATIONS_MASK,
                    ) {
                        let full = completed / 2;
                        for i in 0..full {
                            let row_start = start + i * 24;
                            pool_fields[i] = (row_start, row_start + 8, None);
                        }
                        complete_pools = full;
                    } else if !log.overflowed {
                        for (i, &pointer) in pool_pointers[..valid_pools].iter().enumerate() {
                            let Some(pool_vtable) =
                                bspan(log, memory, Some(pointer), 8, AIR_REGISTRATIONS_MASK)
                            else {
                                break;
                            };
                            let Some(wings) = bspan(
                                log,
                                memory,
                                pointer.checked_add(engine_native_parts::cair_wing_pool::WINGS),
                                16,
                                AIR_REGISTRATIONS_MASK,
                            ) else {
                                break;
                            };
                            pool_fields[i] = (pool_vtable, wings, None);
                            complete_pools += 1;
                        }
                    }
                }
                if log.overflowed {
                    return false;
                }
                for index in 0..complete_pools {
                    let pointer = pool_pointers[index];
                    let (pool_vtable, wings, base_ref_at) = pool_fields[index];
                    if bases_pool_u64(log, pool_vtable) != expected_pool {
                        return false;
                    }
                    if let (Some(expected_handle), Some(at)) = (expected_base_handle, base_ref_at)
                        && bases_pool_u64(log, at) != expected_handle
                    {
                        *pools_name_base = false;
                    }
                    reached.pool(pointer);
                    let mut header = [0u8; 16];
                    header.copy_from_slice(&log.bytes[wings..wings + 16]);
                    let members = match Array::from_header(header, 8) {
                        Some(array) => array,
                        None => return false,
                    };
                    registration_wings = registration_wings
                        .and_then(|count| count.checked_add(members.count as usize));
                    if let Some(carrier) = carrier.as_mut() {
                        carrier.begin_pool(pointer, members);
                    }
                    *demand = demand.and_then(|[rows, wings]| {
                        Some([rows, wings.checked_add(members.count as usize)?])
                    });
                    let mut wing_first = 0u32;
                    while wing_first < members.count {
                        let wing_chunk =
                            ((members.count - wing_first) as usize).min(REG_MIRROR_BATCH);
                        let wing_address = members.element(wing_first, 8);
                        let wing_block = match bspan(
                            log,
                            memory,
                            wing_address,
                            wing_chunk * 8,
                            AIR_REGISTRATIONS_MASK,
                        ) {
                            Some(start) => start,
                            None => return false,
                        };
                        let mut wing_pointers = [0usize; REG_MIRROR_BATCH];
                        for (wing_index, destination) in
                            wing_pointers[..wing_chunk].iter_mut().enumerate()
                        {
                            let wing = match block_word(log, wing_block, wing_index) {
                                Some(wing) => wing,
                                None => return false,
                            };
                            if wing == 0 {
                                return false;
                            }
                            *destination = wing;
                        }
                        let mut fields = [(0usize, 0usize); REG_MIRROR_BATCH];
                        let mut complete_wings = 0;
                        const WING_REG_FIELDS: [engine_native_memory::memory::RecordField; 2] = [
                            engine_native_memory::memory::RecordField {
                                source_offset: 0,
                                destination_offset: 0,
                                len: 32,
                            },
                            engine_native_memory::memory::RecordField {
                                source_offset: engine_native_parts::cair_wing_layout::POOL,
                                destination_offset: 32,
                                len: 8,
                            },
                        ];
                        const WING_REG_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
                            match engine_native_memory::memory::RecordLayout::new(
                                &WING_REG_FIELDS,
                                40,
                            ) {
                                Some(layout) => layout,
                                None => unreachable!(),
                            };
                        if let Some((start, completed)) = log.take_records(
                            memory,
                            engine_native_memory::memory::RecordSources::Pointers(
                                &wing_pointers[..wing_chunk],
                            ),
                            &WING_REG_LAYOUT,
                            AIR_REGISTRATIONS_MASK,
                        ) {
                            let full = completed / 2;
                            let partial = completed % 2;
                            for wing_index in 0..full {
                                reached.wing(wing_pointers[wing_index]);
                                let row_start = start + wing_index * 40;
                                fields[wing_index] = (row_start, row_start + 32);
                            }
                            if partial > 0 && full < wing_chunk {
                                reached.wing(wing_pointers[full]);
                            }
                            complete_wings = full;
                        } else if !log.overflowed {
                            for (wing_index, &wing) in wing_pointers[..wing_chunk].iter().enumerate() {
                                let identity =
                                    match bspan(log, memory, Some(wing), 32, AIR_REGISTRATIONS_MASK) {
                                        Some(start) => start,
                                        None => break,
                                    };
                                reached.wing(wing);
                                let backlink = match bspan(
                                    log,
                                    memory,
                                    wing.checked_add(engine_native_parts::cair_wing_layout::POOL),
                                    8,
                                    AIR_REGISTRATIONS_MASK,
                                ) {
                                    Some(start) => start,
                                    None => break,
                                };
                                fields[wing_index] = (identity, backlink);
                                complete_wings += 1;
                            }
                        }
                        if log.overflowed {
                            return false;
                        }
                        for (wing_index, &(identity, backlink)) in
                            fields[..complete_wings].iter().enumerate()
                        {
                            if bases_pool_u64(log, identity) != expected_primary
                                || bases_pool_u64(log, identity + 16) != expected_secondary
                            {
                                return false;
                            }
                            if bases_pool_u64(log, backlink) != pointer as u64
                                || bases_pool_u64(log, identity + 24) == 0
                            {
                                return false;
                            }
                            if let Some(carrier) = carrier.as_mut() {
                                carrier.wing(wing_pointers[wing_index]);
                            }
                        }
                        if complete_wings != wing_chunk {
                            return false;
                        }
                        wing_first += wing_chunk as u32;
                    }
                    if let Some(carrier) = carrier.as_mut() {
                        carrier.finish_pool();
                    }
                }
                if complete_pools != chunk || log.overflowed {
                    return false;
                }
                pool_first += chunk as u32;
            }
            if let Some(carrier) = carrier.as_mut() {
                carrier.finish_registration(registration_wings);
            }
            if log.overflowed {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
pub(super) fn copy_air_bases_pass(
    job: &mut AirBasesJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    aces_active: bool,
    ticks: &mut [u64; AIR_BASES_N],
) {
    copy_air_bases_pass_with_context(job, memory, base, game_state, aces_active, ticks);
}

fn copy_air_bases_pass_with_context(
    job: &mut AirBasesJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    aces_active: bool,
    ticks: &mut [u64; AIR_BASES_N],
) {
    let started = qpc();
    job.clear();
    job.game_state = game_state;
    job.aces_active = aces_active;
    let census_mask = if aces_active {
        AIR_BASES_CENSUS_MASK
    } else {
        BASE_VECTORS_MASK
    };
    let census = read_accounting::with_table(TableId::AirBases, || {
        copy_air_bases_census(
            &mut job.log,
            memory,
            base,
            game_state,
            &mut job.census,
            &mut job.roster,
            [&mut job.required_census, &mut job.required_links],
            census_mask,
        )
    });
    ticks[0] += elapsed(started);
    if job.log.overflowed {
        return;
    }
    let (links, countries) = match census {
        Some(census) => census,
        None => {
            copy_air_bases_vectors(job, memory, base, None, ticks);
            return;
        }
    };
    copy_air_bases_vectors(job, memory, base, Some((&links, countries)), ticks);
    if job.log.overflowed || !aces_active {
        return;
    }
    copy_air_aces_pass(job, memory, base, ticks);
}

fn copy_air_aces_pass(
    job: &mut AirBasesJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    ticks: &mut [u64; AIR_BASES_N],
) {
    let _reads = read_accounting::table(TableId::AirAces);
    let aces_started = qpc();
    let mut ace_index = 0;
    let mut country_ptrs = [0usize; ACE_BATCH];
    while ace_index < job.census.len() {
        let chunk = (job.census.len() - ace_index).min(ACE_BATCH);
        for (dst, &(pointer, _)) in country_ptrs[..chunk]
            .iter_mut()
            .zip(&job.census[ace_index..ace_index + chunk])
        {
            *dst = pointer;
        }
        let Some((hdr_start, completed)) = job.log.take_records(
            memory,
            engine_native_memory::memory::RecordSources::Pointers(&country_ptrs[..chunk]),
            &COUNTRY_ACES_LAYOUT,
            AIR_ACES_MASK,
        ) else {
            break;
        };
        if job.log.overflowed {
            break;
        }
        let mut failed = completed < chunk;
        for i in 0..completed {
            let (pointer, slot) = job.census[ace_index + i];
            let mut raw = [0u8; 16];
            raw.copy_from_slice(&job.log.bytes[hdr_start + i * 16..hdr_start + i * 16 + 16]);
            let Some(roster) = Array::from_header(raw, 8) else {
                failed = true;
                break;
            };
            if !copy_air_aces_roster(&mut job.log, memory, base, pointer, slot, &roster)
                || job.log.overflowed
            {
                failed = true;
                break;
            }
        }
        if failed {
            break;
        }
        ace_index += chunk;
    }
    ticks[2] += elapsed(aces_started);
}

#[expect(clippy::too_many_lines, reason = "one pass copies every air-base vector in order")]
fn copy_air_bases_vectors(
    job: &mut AirBasesJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    census: Option<(&Array, u32)>,
    ticks: &mut [u64; AIR_BASES_N],
) {
    let _reads = read_accounting::table(TableId::AirBases);
    let vectors_started = qpc();
    let AirBasesJob {
        log,
        carrier: staged,
        game_state,
        seen_links,
        seen_link_index,
        registration_demand: job_registration_demand,
        slot_run,
        slot_report,
        carry: carry_run,
        registration_store,
        reached,
        segments,
        registration_work,
        ..
    } = job;
    let mut slots_pass = SlotPass {
        run: *slot_run,
        report: slot_report,
    };
    let mut carry = CarryPass {
        run: *carry_run,
        store: registration_store.as_deref_mut(),
        reached,
        segments,
        work: registration_work,
    };
    let mut complete = false;
    if let Some(store) = carry.store.as_deref_mut() {
        store.begin();
    }
    let carrier::Job {
        log: carrier_log,
        index,
        required_index,
        bases: carrier_bases,
        registrations: carrier_registrations,
        scratch,
        demand: staged_demand,
        seed,
    } = staged;
    let index = std::cell::RefCell::new(super::carrier_memory::ExactIndex::new(index));
    *seed = super::carrier_memory::seed_census(carrier_log.get_mut(), log, &mut index.borrow_mut());
    *required_index = index.borrow().required_slots();
    let (lengths, demand) = {
        let optional = super::carrier_memory::CaptureMemory::new(carrier_log, memory, &index);
        let countries = seed.and_then(|()| ccountry::Reader::new(&optional, base, *game_state));
        let refusal = countries.as_ref().err().copied();
        let mut observer = countries.as_ref().ok().map(|countries| {
            cair_base::CarrierCapture::new(
                &optional,
                base,
                *game_state,
                countries,
                carrier::buffers(carrier_bases, carrier_registrations, scratch),
            )
        });
        (|| {
            let manager_spans = log.spans.len();
            let manager = match bspan(
                &mut *log,
                memory,
                (*game_state).checked_add(cgame_state::STRATEGIC_AIR_MANAGER),
                8,
                BASE_VECTORS_MASK,
            ) {
                Some(start) => match usize::try_from(bases_pool_u64(&*log, start))
                    .ok()
                    .filter(|&pointer| pointer != 0)
                {
                    Some(manager) => manager,
                    None => {
                        ticks[0] += elapsed(vectors_started);
                        return;
                    }
                },
                None => {
                    ticks[0] += elapsed(vectors_started);
                    return;
                }
            };
            let vtable = bspan(&mut *log, memory, Some(manager), 8, BASE_VECTORS_MASK);
            let expected_manager = engine_sites::at(base, cstrategic_air_manager::VTABLE_RVA);
            let manager_ok = match (vtable, expected_manager) {
                (Some(start), Some(expected)) => bases_pool_u64(&*log, start) == expected as u64,
                _ => false,
            };
            let mut headers = [(0usize, 0u32, true); 4];
            let mut headers_ok = manager_ok;
            for (slot, (offset, indexed)) in [
                (cstrategic_air_manager::STATE_AIR_BASES, true),
                (cstrategic_air_manager::STATE_ROCKET_BASES, true),
                (cstrategic_air_manager::STATE_GUN_BASES, true),
                (cstrategic_air_manager::STATELESS_AIR_BASES, false),
            ]
            .into_iter()
            .enumerate()
            {
                let header = bspan(
                    &mut *log,
                    memory,
                    manager.checked_add(offset),
                    16,
                    BASE_VECTORS_MASK,
                );
                match header {
                    Some(start) => {
                        let mut raw = [0u8; 16];
                        raw.copy_from_slice(&log.bytes[start..start + 16]);
                        match Array::from_header(raw, 8) {
                            Some(array) => {
                                headers[slot] = (start, array.count, indexed);
                                let _ = array;
                            }
                            None => headers_ok = false,
                        }
                    }
                    None => headers_ok = false,
                }
                if log.overflowed {
                    ticks[0] += elapsed(vectors_started);
                    return;
                }
            }
            let mut bases_alive = headers_ok;
            let mut reg_alive = headers_ok && census.is_some();
            let mut registration_demand = Some([0usize; 2]);
            let mut bases_ticks = 0u64;
            let mut reg_ticks = 0u64;
            let changes = carry.run.changes;
            let membership = carry
                .store
                .is_some()
                .then(|| changes.membership())
                .flatten();
            if let Some(store) = carry.store.as_deref_mut() {
                store.census.read(log.spans.len() - manager_spans);
            }
            let base_vtables = BaseVtables::resolve(base);
            for (array, (header_start, count, indexed)) in headers.into_iter().enumerate() {
                if !bases_alive && !reg_alive {
                    break;
                }
                let mut raw = [0u8; 16];
                raw.copy_from_slice(&log.bytes[header_start..header_start + 16]);
                let Some(slots) = Array::from_header(raw, 8) else {
                    break;
                };
                let _ = count;
                let (first_span, start) = (log.spans.len(), log.bytes.len());
                let held = match carry.store.as_deref_mut() {
                    Some(store) if indexed => store.census.slots(array, slots, membership),
                    _ => None,
                };
                let copied = match held {
                    Some((spans, bytes)) => {
                        if !log.splice(spans, bytes) {
                            break;
                        }
                        slots.count as usize
                    }
                    None => {
                        let copied = take_slots(&mut *log, memory, slots);
                        if let Some(store) = carry.store.as_deref_mut() {
                            if indexed {
                                let fresh = super::census_store::Fresh {
                                    spans: &log.spans[first_span..],
                                    bytes: &log.bytes[start..],
                                    start,
                                };
                                let complete = copied == slots.count as usize && !log.overflowed;
                                store
                                    .census
                                    .hold_slots(array, slots, membership, complete, &fresh);
                            } else {
                                store.census.read(log.spans.len() - first_span);
                            }
                        }
                        copied
                    }
                };
                for index in 0..copied as u32 {
                    if !bases_alive && !reg_alive {
                        break;
                    }
                    let pointer =
                        match usize::try_from(bases_pool_u64(&*log, start + index as usize * 8))
                            .ok()
                            .filter(|&pointer| pointer != 0)
                        {
                            Some(pointer) => pointer,
                            None => {
                                if indexed {
                                    continue;
                                }
                                bases_alive = false;
                                reg_alive = false;
                                break;
                            }
                        };
                    let slot = (array, index);
                    if bases_alive {
                        let begin = qpc();
                        let from = (log.spans.len(), log.bytes.len());
                        let carried = indexed
                            .then(|| carry.carry_row(&mut *log, pointer, slot))
                            .flatten();
                        let (handle, certificate) = match carried {
                            Some((handle, certificate, source)) => {
                                if let Some(carrier) = observer.as_mut() {
                                    carrier.begin_base(pointer, handle, false);
                                }
                                optional.set_mask(1);
                                if let Some(carrier) = observer.as_mut() {
                                    carrier.authenticated_base(source);
                                }
                                (handle, Some(certificate))
                            }
                            None => {
                                let (identity_ok, handle) =
                                    base_identity(&mut *log, memory, base_vtables, pointer);
                                if !identity_ok {
                                    bases_alive = false;
                                    reg_alive = false;
                                    bases_ticks += elapsed(begin);
                                    break;
                                }
                                let certificate = (indexed && carry.store.is_some())
                                    .then(|| changes.sequence(handle))
                                    .flatten();
                                if let Some(carrier) = observer.as_mut() {
                                    carrier.begin_base(pointer, handle, !indexed);
                                }
                                optional.set_mask(1);
                                match copy_air_base_row(
                                    &mut *log,
                                    memory,
                                    base_vtables,
                                    pointer,
                                    indexed.then_some(index),
                                    handle,
                                ) {
                                    Some(source) => {
                                        if let Some(carrier) = observer.as_mut() {
                                            carrier.authenticated_base(source);
                                        }
                                        if indexed {
                                            carry.hold_row(
                                                &*log,
                                                from,
                                                pointer,
                                                slot,
                                                handle,
                                                certificate,
                                                source,
                                            );
                                        }
                                    }
                                    None => bases_alive = false,
                                }
                                if !indexed && let Some(store) = carry.store.as_deref_mut() {
                                    store.census.read(log.spans.len() - from.0);
                                }
                                (handle, certificate)
                            }
                        };
                        bases_ticks += elapsed(begin);
                        if reg_alive {
                            let _reads = read_accounting::table(TableId::AirBaseRegistrations);
                            let begin = qpc();
                            let (links, countries) = census.expect("reg takes need census links");
                            optional.set_mask(2);
                            if !registrations(
                                &mut *log,
                                memory,
                                base,
                                handle,
                                certificate,
                                pointer,
                                !indexed,
                                links,
                                countries,
                                &mut *seen_links,
                                &mut *seen_link_index,
                                &mut registration_demand,
                                &mut observer,
                                &mut slots_pass,
                                &mut carry,
                            ) {
                                reg_alive = false;
                            }
                            reg_ticks += elapsed(begin);
                        }
                    } else if reg_alive {
                        let _reads = read_accounting::table(TableId::AirBaseRegistrations);
                        let begin = qpc();
                        let (identity_ok, handle) =
                            base_identity(&mut *log, memory, base_vtables, pointer);
                        if !identity_ok {
                            reg_alive = false;
                            reg_ticks += elapsed(begin);
                            break;
                        }
                        let certificate = (indexed && carry.store.is_some())
                            .then(|| changes.sequence(handle))
                            .flatten();
                        if let Some(carrier) = observer.as_mut() {
                            carrier.begin_base(pointer, handle, !indexed);
                        }
                        optional.set_mask(2);
                        let (links, countries) = census.expect("reg takes need census links");
                        if !registrations(
                            &mut *log,
                            memory,
                            base,
                            handle,
                            certificate,
                            pointer,
                            !indexed,
                            links,
                            countries,
                            &mut *seen_links,
                            &mut *seen_link_index,
                            &mut registration_demand,
                            &mut observer,
                            &mut slots_pass,
                            &mut carry,
                        ) {
                            reg_alive = false;
                        }
                        reg_ticks += elapsed(begin);
                    }
                    optional.set_mask(1);
                    let dense_started = qpc();
                    if let Some(carrier) = observer.as_mut() {
                        carrier.finish_base(reg_alive);
                    }
                    bases_ticks += elapsed(dense_started);
                    if log.overflowed {
                        break;
                    }
                }
                if copied != slots.count as usize {
                    bases_alive = false;
                    reg_alive = false;
                }
                if log.overflowed {
                    break;
                }
            }
            if reg_alive && !log.overflowed {
                *job_registration_demand = registration_demand;
            }
            complete = reg_alive && !log.overflowed;
            ticks[0] += elapsed(vectors_started)
                .saturating_sub(bases_ticks)
                .saturating_sub(reg_ticks);
            ticks[0] += bases_ticks;
            ticks[1] += reg_ticks;
        })();
        if let Some(store) = carry.store.as_deref_mut() {
            store.finish(complete);
        }
        if let Some(carrier) = observer.as_mut() {
            carrier.finish_walk();
        }
        observer.as_ref().map_or(
            (
                cair_base::CarrierLengths::default(),
                cair_base::CarrierDemand {
                    failure: refusal,
                    ..Default::default()
                },
            ),
            |carrier| (carrier.lengths(), carrier.demand()),
        )
    };
    *required_index = (*required_index).max(index.borrow().required_slots());
    carrier_bases.install(lengths, demand);
    carrier_registrations.install(lengths, demand);
    *staged_demand = demand;
}

#[derive(Clone, Copy)]
struct StateWorkItem {
    array: usize,
    index: u32,
    pointer: usize,
    carried_row: Option<(u64, (u64, u64), cair_base::Row)>,
}

struct StateOutcome {
    pointer: usize,
    slot: (usize, u32),
    handle: u64,
    certificate: Option<(u64, u64)>,
    row: Option<cair_base::Row>,
    row_spans: std::ops::Range<usize>,
    row_bytes: std::ops::Range<usize>,
    reg_demand: [usize; 2],
    built: Option<(
        std::sync::Arc<super::registration_store::CarriedRaw>,
        Vec<(u32, u32)>,
        (u64, u64),
    )>,
    fuel_containers: Option<Result<Vec<super::state_fuel_inputs::Container>, &'static str>>,
}

#[derive(Default)]
pub struct AirBasesShard {
    base: usize,
    game_state: usize,
    links: Array,
    countries_count: u32,
    slot_run: crate::air_base_changes::SlotRun,
    carry_run: CarryRun,
    state_items: Vec<StateWorkItem>,
    host_items: Vec<usize>,
    ace_countries: Vec<(usize, u32)>,
    log: RawLog<AIR_BASES_N>,
    ace_log: RawLog<AIR_BASES_N>,
    carrier_log: std::cell::RefCell<RawLog<2>>,
    carrier_index: Vec<usize>,
    carrier_bases: carrier::Bases,
    carrier_registrations: carrier::Registrations,
    carrier_scratch: carrier::Scratch,
    seen_links: Vec<(u32, u32)>,
    seen_link_index: Vec<usize>,
    reached: Reached,
    state_outcomes: Vec<StateOutcome>,
    host_demand: [usize; 2],
    host_census_spans: usize,
    carrier_demand: cair_base::CarrierDemand,
    slot_report: crate::air_base_changes::SlotReport,
    registration_work: collector_observers::air_base_carry_changes::Work,
    fuel_resolved: Vec<cair_base::ResolvedLink>,
    fuel_native_bytes: u64,
    ok: bool,
    ace_failed: bool,
}

impl std::fmt::Debug for AirBasesShard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AirBasesShard")
            .field("state_items", &self.state_items.len())
            .field("host_items", &self.host_items.len())
            .field("ace_countries", &self.ace_countries.len())
            .field("ok", &self.ok)
            .finish_non_exhaustive()
    }
}

impl AirBasesShard {
    fn allocated_bytes(&self) -> u64 {
        use collector_primitives::raw_memory::vector_bytes;
        vector_bytes(&self.state_items)
            + vector_bytes(&self.host_items)
            + vector_bytes(&self.ace_countries)
            + vector_bytes(&self.carrier_index)
            + vector_bytes(&self.seen_links)
            + vector_bytes(&self.seen_link_index)
            + vector_bytes(&self.state_outcomes)
    }

    fn reset(
        &mut self,
        base: usize,
        game_state: usize,
        links: Array,
        countries_count: u32,
        slot_run: crate::air_base_changes::SlotRun,
        carry_run: CarryRun,
        link_capacity: usize,
    ) {
        self.base = base;
        self.game_state = game_state;
        self.links = links;
        self.countries_count = countries_count;
        self.slot_run = slot_run;
        self.carry_run = carry_run;
        self.state_items.clear();
        self.host_items.clear();
        self.ace_countries.clear();
        self.log.clear();
        self.ace_log.clear();
        self.carrier_log.get_mut().clear();
        self.seen_links.clear();
        if self.seen_link_index.len() < link_capacity
            && reserve_to(&mut self.seen_link_index, link_capacity).is_ok()
        {
            self.seen_link_index.resize(link_capacity, usize::MAX);
        }
        self.seen_link_index.fill(usize::MAX);
        self.reached.clear();
        self.state_outcomes.clear();
        self.host_demand = [0; 2];
        self.host_census_spans = 0;
        self.carrier_demand = cair_base::CarrierDemand::default();
        self.slot_report = Default::default();
        self.registration_work = Default::default();
        self.carrier_bases.reset();
        self.carrier_registrations.reset();
        self.fuel_native_bytes = 0;
        self.ok = false;
        self.ace_failed = false;
    }

    fn presize_carrier(&mut self, demand: cair_base::CarrierDemand) {
        allocation::advisory(|| {
            let _ = self.carrier_bases.prepare(demand);
            let _ = self.carrier_registrations.prepare(demand);
            let _ = self.carrier_scratch.prepare(demand);
        });
    }

    pub fn capture<M: Memory>(&mut self, memory: &M) {
        self.ok = true;
        self.ace_failed = false;
        self.capture_bases(memory);
        if !self.ace_countries.is_empty() && !self.log.overflowed {
            self.capture_aces(memory);
        }
    }

    fn capture_bases<M: Memory>(&mut self, memory: &M) {
        use collector_observers::air_base_carry_changes::Work;
        let base = self.base;
        let base_vtables = BaseVtables::resolve(base);
        let changes = self.carry_run.changes;
        let mut slots_pass = SlotPass {
            run: self.slot_run,
            report: &mut self.slot_report,
        };
        let mut no_carrier: Option<cair_base::CarrierCapture<'_, M>> = None;
        let link_table = self.links.data..self.links.data + self.links.count as usize * 4;
        let mut reg_alive = true;
        if !self.state_items.is_empty() {
            let _ = allocation::advisory(|| {
                allocation::reserve(&mut self.state_outcomes, self.state_items.len())
            });
            let fuel_counted = super::state_fuel_inputs::Counted {
                memory,
                bytes: std::cell::Cell::new(0),
            };
            let fuel_countries =
                ccountry::Reader::new(&fuel_counted, base, self.game_state).ok();
            if let Some(countries) = fuel_countries.as_ref() {
                let link_len = countries.arrays()[1].count as usize;
                if self.fuel_resolved.len() < link_len {
                    let missing = link_len - self.fuel_resolved.len();
                    if allocation::advisory(|| allocation::reserve(&mut self.fuel_resolved, missing))
                        .is_ok()
                    {
                        self.fuel_resolved.resize(link_len, None);
                    }
                }
                self.fuel_resolved.fill(None);
            }
            let mut fuel_pool_database = cair_base::PoolDatabase::default();
            for item in self.state_items.iter().copied() {
                let row_span_start = self.log.spans.len();
                let row_byte_start = self.log.bytes.len();
                let (handle, certificate, fresh_row) = match item.carried_row {
                    Some((handle, cert, _row)) => (handle, Some(cert), None),
                    None => {
                        let _reads = read_accounting::table(TableId::AirBases);
                        let (identity_ok, handle) =
                            base_identity(&mut self.log, memory, base_vtables, item.pointer);
                        if !identity_ok || self.log.overflowed {
                            self.ok = false;
                            return;
                        }
                        let cert = changes.sequence(handle);
                        let Some(row) = copy_air_base_row(
                            &mut self.log,
                            memory,
                            base_vtables,
                            item.pointer,
                            Some(item.index),
                            handle,
                        ) else {
                            self.ok = false;
                            return;
                        };
                        if self.log.overflowed {
                            self.ok = false;
                            return;
                        }
                        (handle, cert, Some(row))
                    }
                };
                let row_span_end = self.log.spans.len();
                let row_byte_end = self.log.bytes.len();
                if !reg_alive {
                    continue;
                }
                let reg_started = qpc();
                let reg_span_start = self.log.spans.len();
                let reg_byte_start = self.log.bytes.len();
                self.reached.clear();
                let mut reg_demand = Some([0usize; 2]);
                let mut dense_snapshot = DenseSnapshot::default();
                let mut pools_name_base = true;
                {
                    let _reads = read_accounting::table(TableId::AirBaseRegistrations);
                    if !copy_air_base_registrations(
                        &mut self.log,
                        memory,
                        base,
                        item.pointer,
                        &mut dense_snapshot,
                        &self.links,
                        self.countries_count,
                        &mut self.seen_links,
                        &mut self.seen_link_index,
                        &mut reg_demand,
                        &mut no_carrier,
                        &mut slots_pass,
                        &mut self.reached,
                        Some(handle),
                        &mut pools_name_base,
                    ) {
                        self.registration_work.note(Work::FRESH, reg_started);
                        self.ok = false;
                        reg_alive = false;
                        if self.log.overflowed {
                            return;
                        }
                        continue;
                    }
                    if self.log.overflowed {
                        self.registration_work.note(Work::FRESH, reg_started);
                        self.ok = false;
                        return;
                    }
                }
                let certificate = certificate.filter(|_| pools_name_base);
                if certificate.is_some() {
                    let _reads = read_accounting::table(TableId::AirBaseRegistrations);
                    snapshot_state_countries(
                        &mut self.log,
                        memory,
                        item.pointer,
                        &mut dense_snapshot,
                    );
                    if self.log.overflowed {
                        self.registration_work.note(Work::FRESH, reg_started);
                        self.ok = false;
                        return;
                    }
                }
                let Some(read_demand) = reg_demand else {
                    self.registration_work.note(Work::FRESH, reg_started);
                    self.ok = false;
                    reg_alive = false;
                    continue;
                };
                let built = if !self.reached.lost {
                    let fresh = super::registration_store::Fresh {
                        spans: &self.log.spans[reg_span_start..],
                        bytes: &self.log.bytes[reg_byte_start..],
                        start: reg_byte_start,
                        links: &self.reached.links,
                        demand: read_demand,
                        link_table: link_table.clone(),
                        containers: &self.reached.containers,
                        wings: &self.reached.wings,
                    };
                    super::RegistrationStore::build_carried_raw(item.pointer, certificate, &fresh)
                } else {
                    None
                };
                let fuel_containers = if let (Some((raw, _, _)), Some(countries)) =
                    (built.as_ref(), fuel_countries.as_ref())
                {
                    let link_len = countries.arrays()[1].count as usize;
                    if self.fuel_resolved.len() >= link_len {
                        let _reads = read_accounting::table(TableId::AirBaseRegistrations);
                        let containers = super::state_fuel_inputs::read_carried_membership(
                            raw,
                            &fuel_counted,
                            base,
                            handle,
                            item.pointer,
                            countries,
                            &mut self.fuel_resolved[..link_len],
                            &mut fuel_pool_database,
                        );
                        Some(containers)
                    } else {
                        None
                    }
                } else {
                    None
                };
                self.registration_work.note(Work::FRESH, reg_started);
                if allocation::advisory(|| allocation::reserve(&mut self.state_outcomes, 1)).is_err()
                {
                    self.ok = false;
                    return;
                }
                self.state_outcomes.push(StateOutcome {
                    pointer: item.pointer,
                    slot: (item.array, item.index),
                    handle,
                    certificate,
                    row: fresh_row,
                    row_spans: row_span_start..row_span_end,
                    row_bytes: row_byte_start..row_byte_end,
                    reg_demand: read_demand,
                    built,
                    fuel_containers,
                });
            }
            self.fuel_native_bytes = fuel_counted.bytes.get();
        }
        if !self.host_items.is_empty() {
            let index = std::cell::RefCell::new(super::carrier_memory::ExactIndex::new(
                &mut self.carrier_index,
            ));
            let optional =
                super::carrier_memory::CaptureMemory::new(&self.carrier_log, memory, &index);
            let countries = ccountry::Reader::new(&optional, base, self.game_state);
            let mut observer = match countries.as_ref() {
                Ok(countries) => Some(cair_base::CarrierCapture::new(
                    &optional,
                    base,
                    self.game_state,
                    countries,
                    carrier::buffers(
                        &mut self.carrier_bases,
                        &mut self.carrier_registrations,
                        &mut self.carrier_scratch,
                    ),
                )),
                Err(reason) => {
                    self.carrier_demand.failure = Some(*reason);
                    self.ok = false;
                    return;
                }
            };
            let mut host_demand = Some([0usize; 2]);
            for &pointer in &self.host_items {
                let from_spans = self.log.spans.len();
                let _handle = {
                    let _reads = read_accounting::table(TableId::AirBases);
                    let (identity_ok, handle) =
                        base_identity(&mut self.log, memory, base_vtables, pointer);
                    if !identity_ok || self.log.overflowed {
                        self.ok = false;
                        return;
                    }
                    if let Some(carrier) = observer.as_mut() {
                        carrier.begin_base(pointer, handle, true);
                    }
                    optional.set_mask(1);
                    let Some(source) = copy_air_base_row(
                        &mut self.log,
                        memory,
                        base_vtables,
                        pointer,
                        None,
                        handle,
                    ) else {
                        self.ok = false;
                        return;
                    };
                    if let Some(carrier) = observer.as_mut() {
                        carrier.authenticated_base(source);
                    }
                    self.host_census_spans += self.log.spans.len() - from_spans;
                    handle
                };
                if !reg_alive {
                    if let Some(carrier) = observer.as_mut() {
                        carrier.finish_base(false);
                    }
                    continue;
                }
                let reg_started = qpc();
                self.reached.clear();
                optional.set_mask(2);
                let reg_ok = {
                    let _reads = read_accounting::table(TableId::AirBaseRegistrations);
                    let mut _pools_name_base = true;
                    copy_air_base_registrations(
                        &mut self.log,
                        memory,
                        base,
                        pointer,
                        &mut DenseSnapshot::default(),
                        &self.links,
                        self.countries_count,
                        &mut self.seen_links,
                        &mut self.seen_link_index,
                        &mut host_demand,
                        &mut observer,
                        &mut slots_pass,
                        &mut self.reached,
                        None,
                        &mut _pools_name_base,
                    )
                };
                self.registration_work.note(Work::UNCARRIED, reg_started);
                optional.set_mask(1);
                if let Some(carrier) = observer.as_mut() {
                    carrier.finish_base(reg_ok);
                }
                if !reg_ok {
                    self.ok = false;
                    reg_alive = false;
                    if self.log.overflowed {
                        return;
                    }
                    continue;
                }
                if self.log.overflowed {
                    self.ok = false;
                    return;
                }
            }
            if let Some(carrier) = observer.as_mut() {
                carrier.finish_walk();
                self.carrier_demand = carrier.demand();
            }
            match host_demand {
                Some(d) => self.host_demand = d,
                None => {
                    self.ok = false;
                    return;
                }
            }
        }
    }

    fn capture_aces<M: Memory>(&mut self, memory: &M) {
        let base = self.base;
        let _reads = read_accounting::table(TableId::AirAces);
        let mut ace_index = 0;
        let mut country_ptrs = [0usize; ACE_BATCH];
        while ace_index < self.ace_countries.len() {
            let chunk = (self.ace_countries.len() - ace_index).min(ACE_BATCH);
            for (dst, &(pointer, _)) in country_ptrs[..chunk]
                .iter_mut()
                .zip(&self.ace_countries[ace_index..ace_index + chunk])
            {
                *dst = pointer;
            }
            let Some((hdr_start, completed)) = self.ace_log.take_records(
                memory,
                engine_native_memory::memory::RecordSources::Pointers(&country_ptrs[..chunk]),
                &COUNTRY_ACES_LAYOUT,
                AIR_ACES_MASK,
            ) else {
                self.ace_failed = true;
                break;
            };
            if self.ace_log.overflowed {
                self.ace_failed = true;
                break;
            }
            let mut failed = completed < chunk;
            for i in 0..completed {
                let (pointer, slot) = self.ace_countries[ace_index + i];
                let mut raw = [0u8; 16];
                raw.copy_from_slice(
                    &self.ace_log.bytes[hdr_start + i * 16..hdr_start + i * 16 + 16],
                );
                let Some(roster) = Array::from_header(raw, 8) else {
                    failed = true;
                    break;
                };
                if !copy_air_aces_roster(&mut self.ace_log, memory, base, pointer, slot, &roster)
                    || self.ace_log.overflowed
                {
                    failed = true;
                    break;
                }
            }
            if failed {
                self.ace_failed = true;
                break;
            }
            ace_index += chunk;
        }
    }
}

fn merge_carrier_demand(
    dst: &mut cair_base::CarrierDemand,
    src: cair_base::CarrierDemand,
) {
    dst.bases = dst.bases.saturating_add(src.bases);
    dst.registrations = dst.registrations.saturating_add(src.registrations);
    dst.pools = dst.pools.saturating_add(src.pools);
    dst.countries = dst.countries.saturating_add(src.countries);
    dst.name_bytes = dst.name_bytes.saturating_add(src.name_bytes);
    dst.aces = dst.aces.saturating_add(src.aces);
    dst.forecasts = dst.forecasts.saturating_add(src.forecasts);
    dst.indexed = dst.indexed.max(src.indexed);
    dst.resolved = dst.resolved.max(src.resolved);
    dst.country_terms = dst.country_terms.max(src.country_terms);
    if dst.failure.is_none() {
        dst.failure = src.failure;
    }
}

fn finish_aborted_parallel_vectors(
    job: &mut AirBasesJob,
    memory: &impl Memory,
    base: usize,
    aces_active: bool,
    run_aces: bool,
    ticks: &mut [u64; AIR_BASES_N],
    total_started: i64,
) -> AirBasesCopyReport {
    if let Some(store) = job.registration_store.as_deref_mut() {
        store.finish(false);
    }
    ticks[0] = elapsed(total_started);
    if run_aces && aces_active && !job.log.overflowed {
        copy_air_aces_pass(job, memory, base, ticks);
    }
    let state_inputs_started = qpc();
    super::state_fuel_inputs::capture(job, memory, base);
    ticks[1] += elapsed(state_inputs_started);
    AirBasesCopyReport {
        raw_ok: !job.log.overflowed,
        copy_ticks: *ticks,
    }
}

pub fn copy_air_bases_parallel(
    memory: &impl Memory,
    ctx: AirBasesCopyContext,
    job: &mut AirBasesJob,
    lanes: usize,
    run_shards: impl FnOnce(Vec<AirBasesShard>, &mut dyn FnMut()) -> Option<Vec<AirBasesShard>>,
) -> AirBasesCopyReport {
    if lanes <= 1 || job.registration_store.is_none() {
        return copy_air_bases_refresh(memory, ctx, job);
    }
    job.slot_run = crate::air_base_changes::SlotRun::current();
    job.carry = CarryRun::default();
    let report = copy_air_bases_parallel_inner(memory, ctx, job, lanes, run_shards);
    crate::air_base_changes::record(&job.slot_report);
    collector_observers::air_base_carry_changes::record_work(&job.registration_work);
    if let Some(store) = job.registration_store.as_deref() {
        collector_observers::air_base_carry_changes::record(
            &store.counts(),
            (!job.log.overflowed).then(|| store.bases()),
        );
        collector_observers::air_base_carry_changes::record_census(&store.census_counts());
    }
    job.update_capacity_charge();
    report
}

#[expect(
    clippy::too_many_lines,
    reason = "parallel air bases pass coordinates preamble classification, sharded capture, and deterministic merge"
)]
pub(super) fn copy_air_bases_parallel_inner(
    memory: &impl Memory,
    ctx: AirBasesCopyContext,
    job: &mut AirBasesJob,
    lanes: usize,
    run_shards: impl FnOnce(Vec<AirBasesShard>, &mut dyn FnMut()) -> Option<Vec<AirBasesShard>>,
) -> AirBasesCopyReport {
    use collector_observers::air_base_carry_changes::Work;
    let total_started = qpc();
    let mut ticks = [0u64; AIR_BASES_N];
    let aces_active = replay_data::cadence::should_walk(TableId::AirAces, ctx.hour, ctx.force_full);
    job.clear();
    job.game_state = ctx.game_state;
    job.aces_active = aces_active;
    let census_mask = if aces_active {
        AIR_BASES_CENSUS_MASK
    } else {
        BASE_VECTORS_MASK
    };
    let census = read_accounting::with_table(TableId::AirBases, || {
        copy_air_bases_census(
            &mut job.log,
            memory,
            ctx.base,
            ctx.game_state,
            &mut job.census,
            &mut job.roster,
            [&mut job.required_census, &mut job.required_links],
            census_mask,
        )
    });
    if job.log.overflowed {
        ticks[0] = elapsed(total_started);
        let state_inputs_started = qpc();
        super::state_fuel_inputs::capture(job, memory, ctx.base);
        ticks[1] += elapsed(state_inputs_started);
        return AirBasesCopyReport {
            raw_ok: false,
            copy_ticks: ticks,
        };
    }
    let Some((links, countries)) = census else {
        ticks[0] = elapsed(total_started);
        copy_air_bases_vectors(job, memory, ctx.base, None, &mut ticks);
        let state_inputs_started = qpc();
        super::state_fuel_inputs::capture(job, memory, ctx.base);
        ticks[1] += elapsed(state_inputs_started);
        return AirBasesCopyReport {
            raw_ok: !job.log.overflowed,
            copy_ticks: ticks,
        };
    };
    let mut carrier_index = super::carrier_memory::ExactIndex::new(&mut job.carrier.index);
    job.carrier.seed = super::carrier_memory::seed_census(
        job.carrier.log.get_mut(),
        &job.log,
        &mut carrier_index,
    );
    job.carrier.required_index = carrier_index.required_slots();
    if let Some(store) = job.registration_store.as_deref_mut() {
        store.begin();
    }
    let manager_spans = job.log.spans.len();
    let Some(manager) = bspan(
        &mut job.log,
        memory,
        ctx.game_state.checked_add(cgame_state::STRATEGIC_AIR_MANAGER),
        8,
        BASE_VECTORS_MASK,
    )
    .and_then(|start| usize::try_from(bases_pool_u64(&job.log, start)).ok())
    .filter(|&p| p != 0) else {
        return finish_aborted_parallel_vectors(
            job,
            memory,
            ctx.base,
            aces_active,
            true,
            &mut ticks,
            total_started,
        );
    };
    let vtable = bspan(&mut job.log, memory, Some(manager), 8, BASE_VECTORS_MASK);
    let expected_manager = engine_sites::at(ctx.base, cstrategic_air_manager::VTABLE_RVA);
    let mut headers_ok = match (vtable, expected_manager) {
        (Some(start), Some(expected)) => bases_pool_u64(&job.log, start) == expected as u64,
        _ => false,
    };
    let mut headers = [(0usize, 0u32, true); 4];
    for (slot, (offset, indexed)) in [
        (cstrategic_air_manager::STATE_AIR_BASES, true),
        (cstrategic_air_manager::STATE_ROCKET_BASES, true),
        (cstrategic_air_manager::STATE_GUN_BASES, true),
        (cstrategic_air_manager::STATELESS_AIR_BASES, false),
    ]
    .into_iter()
    .enumerate()
    {
        match bspan(
            &mut job.log,
            memory,
            manager.checked_add(offset),
            16,
            BASE_VECTORS_MASK,
        ) {
            Some(start) => {
                let mut raw = [0u8; 16];
                raw.copy_from_slice(&job.log.bytes[start..start + 16]);
                match Array::from_header(raw, 8) {
                    Some(array) => headers[slot] = (start, array.count, indexed),
                    None => headers_ok = false,
                }
            }
            None => headers_ok = false,
        }
        if job.log.overflowed {
            return finish_aborted_parallel_vectors(
                job,
                memory,
                ctx.base,
                aces_active,
                true,
                &mut ticks,
                total_started,
            );
        }
    }
    let changes = job.carry.changes;
    let membership = changes.membership();
    if let Some(store) = job.registration_store.as_deref_mut() {
        store.census.read(job.log.spans.len() - manager_spans);
    }
    if !headers_ok {
        return finish_aborted_parallel_vectors(
            job,
            memory,
            ctx.base,
            aces_active,
            true,
            &mut ticks,
            total_started,
        );
    }

    let mut array_ranges = [(0usize, 0usize, true); 4];
    let mut vectors_complete = true;
    for (array, (header_start, _count, indexed)) in headers.into_iter().enumerate() {
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&job.log.bytes[header_start..header_start + 16]);
        let Some(slots) = Array::from_header(raw, 8) else {
            return finish_aborted_parallel_vectors(
                job,
                memory,
                ctx.base,
                aces_active,
                true,
                &mut ticks,
                total_started,
            );
        };
        let (first_span, start) = (job.log.spans.len(), job.log.bytes.len());
        let held = if indexed {
            job.registration_store
                .as_deref_mut()
                .and_then(|store| store.census.slots(array, slots, membership))
        } else {
            None
        };
        let copied = match held {
            Some((spans, bytes)) => {
                if !job.log.splice(spans, bytes) {
                    return finish_aborted_parallel_vectors(
                        job,
                        memory,
                        ctx.base,
                        aces_active,
                        true,
                        &mut ticks,
                        total_started,
                    );
                }
                slots.count as usize
            }
            None => {
                let copied = take_slots(&mut job.log, memory, slots);
                if let Some(store) = job.registration_store.as_deref_mut() {
                    if indexed {
                        let fresh = super::census_store::Fresh {
                            spans: &job.log.spans[first_span..],
                            bytes: &job.log.bytes[start..],
                            start,
                        };
                        let complete = copied == slots.count as usize && !job.log.overflowed;
                        store
                            .census
                            .hold_slots(array, slots, membership, complete, &fresh);
                    } else {
                        store.census.read(job.log.spans.len() - first_span);
                    }
                }
                copied
            }
        };
        array_ranges[array] = (start, copied, indexed);
        if copied != slots.count as usize || job.log.overflowed {
            vectors_complete = false;
            break;
        }
    }
    if job.log.overflowed {
        return finish_aborted_parallel_vectors(
            job,
            memory,
            ctx.base,
            aces_active,
            true,
            &mut ticks,
            total_started,
        );
    }

    let planned = job.slot_run.dense;
    enum StateSlot {
        Carried {
            handle: u64,
            pointer: usize,
            segment: u64,
            raw: std::sync::Arc<super::registration_store::CarriedRaw>,
        },
        Fresh(usize),
    }
    let mut state_plan: Vec<StateSlot> = Vec::new();
    let mut fresh_items: Vec<StateWorkItem> = Vec::new();
    let mut host_items: Vec<usize> = Vec::new();
    let mut carried_demand = [0usize; 2];

    let mut plan_ok = true;
    for (array, (start, copied, indexed)) in array_ranges.into_iter().enumerate() {
        for index in 0..copied as u32 {
            let pointer =
                match usize::try_from(bases_pool_u64(&job.log, start + index as usize * 8))
                    .ok()
                    .filter(|&p| p != 0)
                {
                    Some(p) => p,
                    None => {
                        if indexed {
                            continue;
                        }
                        vectors_complete = false;
                        break;
                    }
                };
            if !indexed {
                if allocation::advisory(|| allocation::reserve(&mut host_items, 1)).is_err() {
                    plan_ok = false;
                    break;
                }
                host_items.push(pointer);
                continue;
            }
            let slot = (array, index);
            let carried_row = job
                .registration_store
                .as_deref_mut()
                .and_then(|store| store.census.row(pointer, slot, |handle| changes.sequence(handle)))
                .and_then(|held| {
                    let out = (held.handle, held.certificate, held.row);
                    job.log.splice(held.spans, held.bytes).then_some(out)
                });
            if job.log.overflowed {
                plan_ok = false;
                break;
            }
            if let Some((handle, cert, row)) = carried_row {
                let reg_started = qpc();
                let carry_hit = job.registration_store.as_deref_mut().and_then(|store| {
                    store.visit();
                    store
                        .carryable(handle, pointer, Some(cert), planned)
                        .map(|held| (held.demand, held.segment, held.raw, held.links))
                });
                if let Some((rows, segment, raw, held_links)) = carry_hit {
                    let resolved = held_links.iter().all(|&(country, link_slot)| {
                        resolve_link(
                            &mut job.log,
                            memory,
                            &links,
                            &mut job.seen_links,
                            &mut job.seen_link_index,
                            countries,
                            country,
                        ) == Some(link_slot)
                            && !job.log.overflowed
                    });
                    if job.log.overflowed {
                        plan_ok = false;
                        break;
                    }
                    if resolved {
                        let (Some(d0), Some(d1)) = (
                            carried_demand[0].checked_add(rows[0]),
                            carried_demand[1].checked_add(rows[1]),
                        ) else {
                            plan_ok = false;
                            break;
                        };
                        carried_demand = [d0, d1];
                        if let Some(store) = job.registration_store.as_deref_mut() {
                            store.carried();
                        }
                        job.registration_work.note(Work::CARRIED, reg_started);
                        if allocation::advisory(|| allocation::reserve(&mut state_plan, 1)).is_err()
                        {
                            plan_ok = false;
                            break;
                        }
                        state_plan.push(StateSlot::Carried {
                            handle,
                            pointer,
                            segment,
                            raw,
                        });
                        continue;
                    }
                }
                if allocation::advisory(|| {
                    allocation::reserve(&mut fresh_items, 1)?;
                    allocation::reserve(&mut state_plan, 1)
                })
                .is_err()
                {
                    plan_ok = false;
                    break;
                }
                let fresh_idx = fresh_items.len();
                fresh_items.push(StateWorkItem {
                    array,
                    index,
                    pointer,
                    carried_row: Some((handle, cert, row)),
                });
                state_plan.push(StateSlot::Fresh(fresh_idx));
            } else {
                if allocation::advisory(|| {
                    allocation::reserve(&mut fresh_items, 1)?;
                    allocation::reserve(&mut state_plan, 1)
                })
                .is_err()
                {
                    plan_ok = false;
                    break;
                }
                let fresh_idx = fresh_items.len();
                fresh_items.push(StateWorkItem {
                    array,
                    index,
                    pointer,
                    carried_row: None,
                });
                state_plan.push(StateSlot::Fresh(fresh_idx));
            }
        }
        if !plan_ok {
            break;
        }
    }
    if !plan_ok {
        return finish_aborted_parallel_vectors(
            job,
            memory,
            ctx.base,
            aces_active,
            true,
            &mut ticks,
            total_started,
        );
    }

    let ace_count = if aces_active { job.census.len() } else { 0 };
    let total_work = fresh_items.len() + host_items.len() + ace_count;
    if total_work == 0 {
        for slot in state_plan {
            if let StateSlot::Carried {
                handle,
                pointer,
                segment,
                raw,
            } = slot
            {
                if allocation::advisory(|| allocation::reserve(&mut job.segments, 1)).is_ok() {
                    job.segments.push(HeldSegment {
                        handle,
                        pointer,
                        id: segment,
                        carried_raw: Some(raw),
                    });
                }
            }
        }
        if vectors_complete {
            job.registration_demand = Some(carried_demand);
        }
        job.carrier.required_index = carrier_index.required_slots();
        job.carrier.demand = cair_base::CarrierDemand::default();
        job.carrier.bases.install(
            cair_base::CarrierLengths::default(),
            cair_base::CarrierDemand::default(),
        );
        job.carrier.registrations.install(
            cair_base::CarrierLengths::default(),
            cair_base::CarrierDemand::default(),
        );
        if let Some(store) = job.registration_store.as_deref_mut() {
            store.finish(vectors_complete);
        }
        ticks[0] = elapsed(total_started);
        let state_inputs_started = qpc();
        super::state_fuel_inputs::capture(job, memory, ctx.base);
        ticks[1] += elapsed(state_inputs_started);
        return AirBasesCopyReport {
            raw_ok: !job.log.overflowed,
            copy_ticks: ticks,
        };
    }
    let shard_count = if total_work < 4 {
        1
    } else {
        lanes.clamp(1, 6).min(total_work)
    };

    let link_cap = job.seen_link_index.len().max(countries as usize);
    let mut shard_carrier_demand = crate::sizing::carrier_demand();
    merge_carrier_demand(&mut shard_carrier_demand, job.carrier.demand);
    shard_carrier_demand.bases = shard_carrier_demand.bases.max(64);
    shard_carrier_demand.registrations = shard_carrier_demand.registrations.max(64);
    shard_carrier_demand.pools = shard_carrier_demand.pools.max(256);
    shard_carrier_demand.countries = shard_carrier_demand.countries.max(256);
    shard_carrier_demand.name_bytes = shard_carrier_demand.name_bytes.max(4096);
    shard_carrier_demand.indexed = shard_carrier_demand.indexed.max(256);
    shard_carrier_demand.resolved = shard_carrier_demand.resolved.max(256);
    shard_carrier_demand.country_terms = shard_carrier_demand.country_terms.max(64);
    shard_carrier_demand.aces = shard_carrier_demand.aces.max(256);
    shard_carrier_demand.forecasts = shard_carrier_demand.forecasts.max(256);
    shard_carrier_demand.failure = None;
    if job.shards.len() < shard_count {
        let missing = shard_count - job.shards.len();
        if allocation::advisory(|| allocation::reserve(&mut job.shards, missing)).is_err() {
            return finish_aborted_parallel_vectors(
                job,
                memory,
                ctx.base,
                aces_active,
                true,
                &mut ticks,
                total_started,
            );
        }
        job.shards.resize_with(shard_count, AirBasesShard::default);
    }
    for shard in &mut job.shards[..shard_count] {
        shard.reset(
            ctx.base,
            ctx.game_state,
            links,
            countries,
            job.slot_run,
            job.carry,
            link_cap,
        );
    }
    let state_cap = fresh_items.len().div_ceil(shard_count);
    let host_cap = host_items.len().div_ceil(shard_count);
    for shard in &mut job.shards[..shard_count] {
        if allocation::advisory(|| {
            allocation::reserve(&mut shard.state_items, state_cap)?;
            allocation::reserve(&mut shard.host_items, host_cap)
        })
        .is_err()
        {
            return finish_aborted_parallel_vectors(
                job,
                memory,
                ctx.base,
                aces_active,
                true,
                &mut ticks,
                total_started,
            );
        }
    }
    for (i, item) in fresh_items.into_iter().enumerate() {
        job.shards[i % shard_count].state_items.push(item);
    }
    for (i, pointer) in host_items.into_iter().enumerate() {
        job.shards[i % shard_count].host_items.push(pointer);
    }
    for shard in &mut job.shards[..shard_count] {
        if !shard.host_items.is_empty() {
            shard.presize_carrier(shard_carrier_demand);
        }
    }
    if aces_active && !job.census.is_empty() {
        let ace_width = job.census.len().div_ceil(shard_count);
        for (shard_idx, chunk) in job.census.chunks(ace_width).enumerate() {
            if allocation::advisory(|| {
                allocation::reserve(&mut job.shards[shard_idx].ace_countries, chunk.len())
            })
            .is_err()
            {
                return finish_aborted_parallel_vectors(
                    job,
                    memory,
                    ctx.base,
                    aces_active,
                    true,
                    &mut ticks,
                    total_started,
                );
            }
            job.shards[shard_idx].ace_countries.extend_from_slice(chunk);
        }
    }

    let prepared_vecs = allocation::advisory(|| {
        let workers: Vec<AirBasesShard> = allocation::vec(shard_count.saturating_sub(1))?;
        let completed: Vec<AirBasesShard> = allocation::vec(job.shards.len())?;
        Ok::<_, std::io::Error>((workers, completed))
    });
    if let Ok((mut workers, mut completed)) = prepared_vecs {
        let mut pool = std::mem::take(&mut job.shards);
        let mut drained = pool.drain(..shard_count);
        let mut local = drained.next().unwrap();
        workers.extend(drained);
        let mut local_ran = false;
        let returned = if workers.is_empty() {
            local_ran = true;
            local.capture(memory);
            Some(Vec::new())
        } else {
            run_shards(workers, &mut || {
                local_ran = true;
                local.capture(memory);
            })
        };
        completed.push(local);
        let Some(worker_shards) = returned else {
            if local_ran {
                let local_shard = &completed[0];
                if local_shard.log.overflowed || local_shard.ace_log.overflowed {
                    job.log.overflowed = true;
                }
                let _ = job.log.append_log(&local_shard.log);
                if aces_active {
                    let _ = job.log.append_log(&local_shard.ace_log);
                }
                merge_carrier_demand(&mut job.carrier.demand, local_shard.carrier_demand);
            }
            completed.extend(pool);
            job.shards = completed;
            return finish_aborted_parallel_vectors(
                job,
                memory,
                ctx.base,
                aces_active,
                !local_ran,
                &mut ticks,
                total_started,
            );
        };
        completed.extend(worker_shards);
        completed.extend(pool);
        job.shards = completed;
    } else {
        for shard in &mut job.shards[..shard_count] {
            shard.capture(memory);
        }
    }

    let shard_failed = job.shards[..shard_count].iter().any(|shard| {
        !shard.ok
            || shard.log.overflowed
            || shard.ace_log.overflowed
            || shard.carrier_log.borrow().overflowed
    });
    if shard_failed {
        let mut any_ace_failed = false;
        for shard in &job.shards[..shard_count] {
            if shard.log.overflowed || shard.ace_log.overflowed {
                job.log.overflowed = true;
            }
            let _ = job.log.append_log(&shard.log);
            job.slot_report.merge(&shard.slot_report);
            job.registration_work.merge(&shard.registration_work);
            merge_carrier_demand(&mut job.carrier.demand, shard.carrier_demand);
        }
        if aces_active {
            for shard in &job.shards[..shard_count] {
                if !any_ace_failed {
                    if !job.log.append_log(&shard.ace_log) {
                        break;
                    }
                    if shard.ace_failed {
                        any_ace_failed = true;
                    }
                }
            }
        }
        return finish_aborted_parallel_vectors(
            job,
            memory,
            ctx.base,
            aces_active,
            false,
            &mut ticks,
            total_started,
        );
    }

    let mut total_demand = carried_demand;
    let mut merge_ok = true;
    for slot in state_plan {
        match slot {
            StateSlot::Carried {
                handle,
                pointer,
                segment,
                raw,
            } => {
                if allocation::advisory(|| allocation::reserve(&mut job.segments, 1)).is_ok() {
                    job.segments.push(HeldSegment {
                        handle,
                        pointer,
                        id: segment,
                        carried_raw: Some(raw),
                    });
                }
            }
            StateSlot::Fresh(fresh_idx) => {
                let shard = &mut job.shards[fresh_idx % shard_count];
                let out = &mut shard.state_outcomes[fresh_idx / shard_count];
                if let Some(store) = job.registration_store.as_deref_mut() {
                    if let Some(row) = out.row {
                        let fresh_row = super::census_store::Fresh {
                            spans: &shard.log.spans[out.row_spans.clone()],
                            bytes: &shard.log.bytes[out.row_bytes.clone()],
                            start: out.row_bytes.start,
                        };
                        store.census.hold_row(
                            out.pointer,
                            out.slot,
                            out.handle,
                            out.certificate,
                            row,
                            &fresh_row,
                        );
                        store.visit();
                    }
                    if let (Some(d0), Some(d1)) = (
                        total_demand[0].checked_add(out.reg_demand[0]),
                        total_demand[1].checked_add(out.reg_demand[1]),
                    ) {
                        total_demand = [d0, d1];
                    } else {
                        merge_ok = false;
                    }
                    if let Some((segment, raw)) = store.install_held(
                        out.handle,
                        out.pointer,
                        planned,
                        out.reg_demand,
                        out.built.take(),
                    ) {
                        if let Some(containers) = out.fuel_containers.take() {
                            store
                                .state_inputs
                                .install_precomputed(out.handle, segment, containers);
                        }
                        if allocation::advisory(|| allocation::reserve(&mut job.segments, 1))
                            .is_ok()
                        {
                            job.segments.push(HeldSegment {
                                handle: out.handle,
                                pointer: out.pointer,
                                id: segment,
                                carried_raw: Some(raw),
                            });
                        }
                    }
                }
            }
        }
    }

    let mut merged_carrier_demand = cair_base::CarrierDemand::default();
    let mut any_ace_failed = false;

    for shard in &job.shards[..shard_count] {
        if !job.log.append_log(&shard.log) {
            merge_ok = false;
        }
        job.slot_report.merge(&shard.slot_report);
        job.registration_work.merge(&shard.registration_work);
        if let Some(store) = job.registration_store.as_deref_mut() {
            store.census.read(shard.host_census_spans);
        }
        if let (Some(d0), Some(d1)) = (
            total_demand[0].checked_add(shard.host_demand[0]),
            total_demand[1].checked_add(shard.host_demand[1]),
        ) {
            total_demand = [d0, d1];
        } else {
            merge_ok = false;
        }
        if !shard.host_items.is_empty() && job.carrier.seed.is_ok() {
            let src_log = shard.carrier_log.borrow();
            if allocation::advisory(|| {
                super::carrier_memory::merge_log(
                    job.carrier.log.get_mut(),
                    &src_log,
                    &mut carrier_index,
                )
            })
            .is_err()
            {
                merge_ok = false;
            }
            merge_carrier_demand(&mut merged_carrier_demand, shard.carrier_demand);
        }
    }
    if aces_active {
        for shard in &job.shards[..shard_count] {
            if !any_ace_failed {
                if !job.log.append_log(&shard.ace_log) {
                    merge_ok = false;
                    break;
                }
                if shard.ace_failed {
                    any_ace_failed = true;
                }
            }
        }
    }

    job.carrier.required_index = carrier_index.required_slots();
    job.carrier.demand = merged_carrier_demand;
    job.carrier
        .bases
        .install(cair_base::CarrierLengths::default(), merged_carrier_demand);
    job.carrier
        .registrations
        .install(cair_base::CarrierLengths::default(), merged_carrier_demand);
    let complete = merge_ok && vectors_complete && !job.log.overflowed;
    if complete {
        job.registration_demand = Some(total_demand);
    }
    if let Some(store) = job.registration_store.as_deref_mut() {
        store.finish(complete);
    }

    let parallel_ticks = elapsed(total_started);
    ticks[0] = parallel_ticks;
    let shard_fuel_bytes: u64 = job.shards[..shard_count]
        .iter()
        .map(|s| s.fuel_native_bytes)
        .fold(0u64, u64::saturating_add);
    let state_inputs_started = qpc();
    super::state_fuel_inputs::capture(job, memory, ctx.base);
    job.state_fuel.native_bytes = job
        .state_fuel
        .native_bytes
        .saturating_add(shard_fuel_bytes);
    ticks[1] += elapsed(state_inputs_started);
    AirBasesCopyReport {
        raw_ok: !job.log.overflowed,
        copy_ticks: ticks,
    }
}

pub fn copy_air_bases_refresh(
    memory: &impl Memory,
    ctx: AirBasesCopyContext,
    job: &mut AirBasesJob,
) -> AirBasesCopyReport {
    job.slot_run = crate::air_base_changes::SlotRun::current();
    job.carry = CarryRun::default();
    let report = copy_air_bases_with_settings(memory, ctx, job);
    crate::air_base_changes::record(&job.slot_report);
    collector_observers::air_base_carry_changes::record_work(&job.registration_work);
    if let Some(store) = job.registration_store.as_deref() {
        collector_observers::air_base_carry_changes::record(
            &store.counts(),
            (!job.log.overflowed).then(|| store.bases()),
        );
        collector_observers::air_base_carry_changes::record_census(&store.census_counts());
    }
    report
}

#[cfg(any(test, feature = "test-support"))]
pub fn copy_air_bases_fixture(
    memory: &impl Memory,
    ctx: AirBasesCopyContext,
    job: &mut AirBasesJob,
) -> AirBasesCopyReport {
    copy_air_bases_with_settings(memory, ctx, job)
}

fn copy_air_bases_with_settings(
    memory: &impl Memory,
    ctx: AirBasesCopyContext,
    job: &mut AirBasesJob,
) -> AirBasesCopyReport {
    let mut ticks = [0u64; AIR_BASES_N];
    copy_air_bases_pass_with_context(
        job,
        memory,
        ctx.base,
        ctx.game_state,
        replay_data::cadence::should_walk(TableId::AirAces, ctx.hour, ctx.force_full),
        &mut ticks,
    );
    let state_inputs_started = qpc();
    super::state_fuel_inputs::capture(job, memory, ctx.base);
    ticks[1] += elapsed(state_inputs_started);
    AirBasesCopyReport {
        raw_ok: !job.log.overflowed,
        copy_ticks: ticks,
    }
}

impl Captured {
    pub fn fail_air_bases_capture(&mut self, reason: &'static str) {
        self.bases.outcome = Outcome::Unavailable { reason };
        self.carrier.reset();
        self.aces.outcome = failed(self.active[3], reason);
        self.names.reset();
        self.bases_raw_mode = false;
    }

    pub fn decode_air_bases_payload(
        &mut self,
        base: usize,
        job: &AirBasesJob,
        decode_ticks: &mut [u64; AIR_BASES_N],
    ) {
        self.active[3] = job.aces_active;
        let recorded = match collector_raw::raw::Recorded::build(&job.log) {
            Ok(recorded) => recorded,
            Err(reason) => {
                self.fail_air_bases_capture(reason);
                return;
            }
        };
        let started = qpc();
        let walked = cair_base::walk(&recorded, base, job.game_state, &mut self.bases.rows);
        self.bases.outcome = bounded(walked, self.bases.rows.len());
        decode_ticks[0] += elapsed(started);
        if !job.aces_active {
            self.aces.outcome = SKIPPED;
            self.names.reset();
            self.bases_raw_mode = false;
            return;
        }
        let started = qpc();
        let recorded = crate::extended::roster_replay::RosterReplay::new(
            &recorded,
            &job.roster,
            base,
            job.game_state,
        );
        let walked = cace::walk(
                &recorded,
                base,
                job.game_state,
                &mut self.aces.rows,
                &mut self.names.first,
            );
        self.aces.outcome = names_outcome(walked, &self.aces.rows, &self.names.first);
        self.names.len = walked.bytes_len;
        self.names.required = walked.required_bytes;
        decode_ticks[2] += elapsed(started);
        self.bases_raw_mode = false;
    }
}
