use crate::{
    clock::qpc,
    slicing::{SliceFingerprints, SliceSelection},
    table_capture::{Arena, CaptureRows},
    table_conversion::{table, unavailable},
};
use engine_allocation::{collect_vec, copy_vec, owned_vec, reserve};
use engine_native_memory::{Memory, walk::{Buffer, Outcome}};
use engine_native::ccountry_supply_system::{self, train_entry as supply_train_entry};
use engine_native_land::supply_node;
use replay_data::{
    rows::ByteRun, rows::Recorded, rows::SparseBytes, rows::SupplyNodeRow, rows::TableId,
    rows::TrainAllocation, rows::TrainInventoryRow, rows::tables,
};
use replay_frame::frame::TableInput;


pub const N: usize = 2;
pub const TABLES: [TableId; N] = [TableId::SupplyNodes, TableId::TrainInventory];
pub const PARTS: usize = 1;
pub const NODE_PARTS: usize = 2;
const _: () = assert!(supply_node::VERTEX == SupplyNodeRow::VERTEX);
const _: () = assert!(PARTS == 1);

#[derive(Clone, Copy, Debug)]
pub struct CaptureContext {
    pub base: usize,
    pub game_state: usize,
    pub hour: i32,
    pub force_full: bool,
}

pub struct Slice {
    pub selection: SliceSelection,
    pub fingerprints: Option<Box<SliceFingerprints>>,
}

pub fn select_countries(
    memory: &impl Memory,
    context: CaptureContext,
    selection: &mut SliceSelection,
    fingerprints: Option<&mut SliceFingerprints>,
) {
    crate::slicing::scan_countries(
        memory,
        context.base,
        context.game_state,
        context.hour,
        context.force_full,
        selection,
        fingerprints,
    );
}

pub fn capture_job(
    memory: &impl Memory,
    context: CaptureContext,
    part: usize,
    nodes: &mut Part,
    trains: Option<&mut Trains>,
    slice: Option<&mut Slice>,
) -> CaptureReport {
    let started = qpc();
    let mut whole = SliceSelection::new();
    let selection = match slice {
        Some(slice) => {
            let _reads = crate::read_accounting::table(TableId::SupplyNodes);
            select_countries(
                memory,
                context,
                &mut slice.selection,
                slice.fingerprints.as_deref_mut(),
            );
            &slice.selection
        }
        None => {
            whole.reset(context.hour, true);
            &whole
        }
    };
    let scan = qpc().saturating_sub(started).max(0) as u64;
    let contains: &dyn Fn(u32) -> bool = &|country| selection.contains(country);
    let select = (!selection.force_full).then_some(contains);
    let mut ticks = [0; N];
    ticks[0] = scan.saturating_add(nodes.capture(memory, context, part, select));
    if let Some(trains) = trains {
        ticks[1] = trains.capture(memory, context, select);
    }
    CaptureReport { ticks }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureReport {
    pub ticks: [u64; N],
}

struct WalkObservations {
    by_check: [std::sync::atomic::AtomicU64; supply_node::ProvinceCheck::ALL.len()],
    last: std::sync::Mutex<Option<(i32, supply_node::ProvinceObservation)>>,
}

#[derive(serde::Serialize)]
struct ObservationStatus {
    hour: i32,
    country: u32,
    index: u32,
    vertex: bool,
    province: u32,
    role: &'static str,
    check: &'static str,
}

impl WalkObservations {
    const fn new() -> Self {
        Self {
            by_check: [const { std::sync::atomic::AtomicU64::new(0) };
                supply_node::ProvinceCheck::ALL.len()],
            last: std::sync::Mutex::new(None),
        }
    }

    fn last_observation(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<(i32, supply_node::ProvinceObservation)>> {
        self.last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn record(&self, count: u64, hour: i32, observed: supply_node::ProvinceObservation) {
        let check = supply_node::ProvinceCheck::ALL
            .iter()
            .position(|check| *check == observed.check)
            .unwrap_or(0);
        self.by_check[check].fetch_add(count, std::sync::atomic::Ordering::Relaxed);
        *self.last_observation() = Some((hour, observed));
    }

    fn total(&self) -> u64 {
        self.by_check
            .iter()
            .map(|count| count.load(std::sync::atomic::Ordering::Relaxed))
            .fold(0, u64::saturating_add)
    }

    fn last(&self) -> Option<ObservationStatus> {
        let (hour, observed) = (*self.last_observation())?;
        Some(ObservationStatus {
            hour,
            country: observed.country,
            index: observed.index & !supply_node::VERTEX,
            vertex: observed.index & supply_node::VERTEX != 0,
            province: observed.province,
            role: observed.role.name(),
            check: observed.check.name(),
        })
    }

    fn checks(&self) -> impl serde::Serialize + '_ {
        crate::status::map(
            supply_node::ProvinceCheck::ALL
                .iter()
                .zip(&self.by_check)
                .map(|(check, count)| {
                    (
                        check.name(),
                        count.load(std::sync::atomic::Ordering::Relaxed),
                    )
                }),
        )
    }
}

static NULL_PROVINCES: WalkObservations = WalkObservations::new();
static PROVINCE_REFUSALS: WalkObservations = WalkObservations::new();
static TRUCK_DEMAND_WITHHELD_ROWS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static LAST_TRUCK_DEMAND_WITHHELD: std::sync::Mutex<Option<(i32, &'static str)>> =
    std::sync::Mutex::new(None);

fn observe_truck_demand_witness(hour: i32, withheld_rows: u32, reason: Option<&'static str>) {
    if withheld_rows > 0 {
        TRUCK_DEMAND_WITHHELD_ROWS.fetch_add(
            u64::from(withheld_rows),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    if let Some(reason) = reason {
        *LAST_TRUCK_DEMAND_WITHHELD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((hour, reason));
    }
}

pub fn truck_demand_witness_status() -> impl serde::Serialize {
    let last = *LAST_TRUCK_DEMAND_WITHHELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::status::status!({
        "withheld_rows": TRUCK_DEMAND_WITHHELD_ROWS.load(std::sync::atomic::Ordering::Relaxed),
        "last_hour": last.map(|(hour, _)| hour),
        "last_reason": last.map(|(_, reason)| reason),
    })
}

fn observe_walk(hour: i32, report: &supply_node::Report) {
    if let Some(observed) = report.last_null_province {
        NULL_PROVINCES.record(u64::from(report.null_provinces), hour, observed);
    }
    if let Some(observed) = report.refusal {
        PROVINCE_REFUSALS.record(1, hour, observed);
    }
}

pub fn node_walk_data() -> impl serde::Serialize {
    crate::status::status!({
        "null_provinces": NULL_PROVINCES.total(),
        "last_null_province": NULL_PROVINCES.last(),
        "province_refusals": PROVINCE_REFUSALS.total(),
        "province_refusals_by_check": PROVINCE_REFUSALS.checks(),
        "last_province_refusal": PROVINCE_REFUSALS.last(),
        "scope": "cumulative supply node walk province checks: ids whose province lookup returns null (zero, outside the census, an empty slot) are recorded as stored; an unreadable slot, a mismatched CProvince or an unreadable census refuses the hour's SupplyNodes read; index is the node index, or the province of a vertex row",
    })
}

#[derive(Default)]
pub struct VehicleWork {
    rows: u64,
    failures: [u64; 3],
}

impl VehicleWork {
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    nodes: usize,
    countries: usize,
    paths: usize,
    entries: usize,
    access: usize,
    access_runs: usize,
}

collector_primitives::capacity_max!(Capacities {
    nodes,
    countries,
    paths,
    entries,
    access,
    access_runs
});

impl Capacities {
    pub fn raise_for_countries(&mut self, slots: usize) {
        use crate::country_scale::{raise, rows};
        raise(&mut self.countries, rows(slots, 1));
    }
}
impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let nodes = supply_node::storage_demand(memory, base, state);
        let trains = ccountry_supply_system::train_storage_demand(memory, base, state);
        if let Ok(count) = nodes {
            crate::country_scale::raise(&mut self.nodes, count);
        }
        if let Ok(demand) = trains {
            crate::country_scale::raise(&mut self.countries, demand.countries);
            crate::country_scale::raise(&mut self.entries, demand.entries);
            crate::country_scale::raise(&mut self.access, demand.access);
            crate::country_scale::raise(&mut self.access_runs, demand.access);
        }
        nodes.and(trains).map(|_| ())
    }
}

pub struct Part {
    nodes: CaptureRows<supply_node::Row>,
    paths: Arena<u32>,
    provinces: supply_node::ProvinceMemo,
}
impl Part {
    fn new(c: &Capacities) -> Self {
        Self {
            nodes: CaptureRows::new(c.nodes),
            paths: Arena::new(c.paths),
            provinces: supply_node::ProvinceMemo::with_scratch()
                .map_err(crate::allocation::io)
                .unwrap_or_default(),
        }
    }
    pub fn vacant() -> Self {
        Self {
            nodes: CaptureRows::new(0),
            paths: Arena::new(0),
            provinces: supply_node::ProvinceMemo::default(),
        }
    }
    fn reset(&mut self) {
        self.nodes.reset();
        self.paths.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.nodes.allocated_bytes()
            + self.paths.allocated_bytes()
            + self.provinces.allocated_bytes()
    }
    fn grow(&mut self, c: &mut Capacities) {
        self.nodes.grow(&mut c.nodes);
        self.paths.grow(&mut c.paths);
    }
    fn record_demand(&mut self, c: &mut Capacities) {
        self.nodes.record_demand(&mut c.nodes);
        self.paths.record_demand(&mut c.paths);
    }
    fn release(&mut self) {
        self.nodes.release();
        self.paths.release();
        self.provinces = Default::default();
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        context: CaptureContext,
        part: usize,
        select: Option<&dyn Fn(u32) -> bool>,
    ) -> u64 {
        self.capture_strided(memory, context, part, PARTS, select)
    }
    pub fn capture_strided(
        &mut self,
        memory: &impl Memory,
        context: CaptureContext,
        part: usize,
        parts: usize,
        select: Option<&dyn Fn(u32) -> bool>,
    ) -> u64 {
        let _reads = crate::read_accounting::table(TableId::SupplyNodes);
        let begin = qpc();
        self.reset();
        self.provinces
            .begin(memory, context.base, context.game_state);
        let nodes = supply_node::walk_part_buffer(
            memory,
            context.base,
            context.game_state,
            part,
            parts,
            Buffer::Growing(&mut self.nodes.rows),
            Buffer::Growing(&mut self.paths.first),
            &mut self.provinces,
            select,
        );
        self.nodes.outcome = nodes.outcome;
        self.paths.len = nodes.paths;
        self.paths.required = nodes.required_paths;
        observe_walk(context.hour, &nodes);
        qpc().saturating_sub(begin).max(0) as u64
    }
}

pub struct Trains {
    countries: CaptureRows<ccountry_supply_system::TrainRow>,
    entries: Arena<supply_train_entry::Row>,
    access: Arena<u8>,
    access_runs: Arena<[u32; 2]>,
    vehicle_failures: [u32; 3],
    required_trucks_withheld: Option<&'static str>,
}
impl Trains {
    fn new(c: &Capacities) -> Self {
        Self {
            countries: CaptureRows::new(c.countries),
            entries: Arena::new(c.entries),
            access: Arena::new(c.access),
            access_runs: Arena::new(c.access_runs),
            vehicle_failures: [0; 3],
            required_trucks_withheld: None,
        }
    }
    pub fn vacant() -> Self {
        Self {
            countries: CaptureRows::new(0),
            entries: Arena::new(0),
            access: Arena::new(0),
            access_runs: Arena::new(0),
            vehicle_failures: [0; 3],
            required_trucks_withheld: None,
        }
    }
    fn reset(&mut self) {
        self.countries.reset();
        self.entries.reset();
        self.access.reset();
        self.access_runs.reset();
        self.vehicle_failures = [0; 3];
        self.required_trucks_withheld = None;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.countries.allocated_bytes()
            + self.entries.allocated_bytes()
            + self.access.allocated_bytes()
            + self.access_runs.allocated_bytes()
    }
    fn grow(&mut self, c: &mut Capacities) {
        self.countries.grow(&mut c.countries);
        self.entries.grow(&mut c.entries);
        self.access.grow(&mut c.access);
        self.access_runs.grow(&mut c.access_runs);
    }
    fn record_demand(&mut self, c: &mut Capacities) {
        self.countries.record_demand(&mut c.countries);
        self.entries.record_demand(&mut c.entries);
        self.access.record_demand(&mut c.access);
        self.access_runs.record_demand(&mut c.access_runs);
    }
    fn release(&mut self) {
        self.countries.release();
        self.entries.release();
        self.access.release();
        self.access_runs.release();
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        context: CaptureContext,
        select: Option<&dyn Fn(u32) -> bool>,
    ) -> u64 {
        let _reads = crate::read_accounting::table(TableId::TrainInventory);
        let begin = qpc();
        self.reset();
        let trains = ccountry_supply_system::walk_trains_buffer(
            memory,
            context.base,
            context.game_state,
            Buffer::Growing(&mut self.countries.rows),
            Buffer::Growing(&mut self.entries.first),
            Buffer::Growing(&mut self.access.first),
            Buffer::Growing(&mut self.access_runs.first),
            select,
        );
        self.countries.outcome = trains.outcome;
        self.entries.len = trains.entries;
        self.entries.required = trains.required_entries;
        self.access.len = trains.access;
        self.access.required = trains.required_access;
        self.access_runs.len = trains.runs;
        self.access_runs.required = trains.required_runs;
        self.vehicle_failures = trains.vehicle_failures;
        self.required_trucks_withheld = trains.required_trucks_withheld;
        observe_truck_demand_witness(
            context.hour,
            trains.vehicle_failures[1],
            trains.required_trucks_withheld,
        );
        qpc().saturating_sub(begin).max(0) as u64
    }
}

pub struct Captured {
    parts: Vec<Part>,
    trains: Trains,
    selection: SliceSelection,
    terminal_failure: Option<&'static str>,
    transient_released: bool,
}
impl Captured {
    pub fn vacant() -> Self {
        Self {
            parts: Vec::new(),
            trains: Trains::vacant(),
            selection: SliceSelection::new(),
            terminal_failure: None,
            transient_released: false,
        }
    }

    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            parts: owned_vec(collect_vec((0..NODE_PARTS).map(|_| Part::new(c)))),
            trains: Trains::new(c),
            selection: SliceSelection::new(),
            terminal_failure: None,
            transient_released: false,
        }
    }

    pub fn selection(&self) -> &SliceSelection {
        &self.selection
    }

    pub fn reset_selection(&mut self, hour: i32, force_full: bool) {
        self.selection.reset(hour, force_full);
    }

    pub fn take_selection(&mut self) -> SliceSelection {
        std::mem::replace(&mut self.selection, SliceSelection::new())
    }

    pub fn restore_selection(&mut self, selection: SliceSelection) {
        self.selection = selection;
    }
    pub fn reset(&mut self) {
        self.terminal_failure = None;
        for part in &mut self.parts {
            part.reset();
        }
        self.trains.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.parts.iter().map(Part::allocated_bytes).sum::<usize>() + self.trains.allocated_bytes()
    }
    pub fn release_transient(&mut self) {
        if self.allocated_bytes() > 4 * 1024 * 1024 {
            for part in &mut self.parts {
                part.release();
            }
            self.trains.release();
            self.transient_released = true;
        }
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        if self.transient_released {
            for part in &mut self.parts {
                part.record_demand(c);
            }
            self.trains.record_demand(c);
        } else {
            for part in &mut self.parts {
                part.grow(c);
            }
            self.trains.grow(c);
        }
    }


    pub fn fail_owned_capture(&mut self, reason: &'static str) -> CaptureReport {
        self.terminal_failure = Some(reason);
        CaptureReport::default()
    }

    pub fn take_part(&mut self, part: usize) -> Part {
        std::mem::replace(&mut self.parts[part], Part::vacant())
    }
    pub fn restore_part(&mut self, part: usize, share: Part) {
        self.parts[part] = share;
    }
    pub fn take_trains(&mut self) -> Trains {
        std::mem::replace(&mut self.trains, Trains::vacant())
    }
    pub fn restore_trains(&mut self, trains: Trains) {
        self.trains = trains;
    }
    pub fn observe_vehicles(&self, work: &mut VehicleWork) {
        if self.terminal_failure.is_some() {
            return;
        }
        let len = match self.trains.countries.outcome {
            Outcome::Rows { len } | Outcome::Truncated { len, .. } => len,
            Outcome::Unavailable { .. } => return,
        };
        work.rows = work.rows.saturating_add(len as u64);
        for (total, count) in work.failures.iter_mut().zip(self.trains.vehicle_failures) {
            *total = total.saturating_add(u64::from(count));
        }
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        if let Some(reason) = self.terminal_failure {
            return [Outcome::Unavailable { reason }; N];
        }
        let (mut len, mut unread) = (0_usize, 0_u32);
        for part in &self.parts {
            match part.nodes.outcome {
                Outcome::Unavailable { reason } => {
                    return [
                        Outcome::Unavailable { reason },
                        self.trains.countries.outcome,
                    ];
                }
                Outcome::Rows { len: rows } => len += rows,
                Outcome::Truncated {
                    len: rows,
                    unread_rows,
                } => {
                    len += rows;
                    unread = unread.saturating_add(unread_rows);
                }
            }
        }
        let nodes = if unread == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: unread,
            }
        };
        [nodes, self.trains.countries.outcome]
    }

    pub fn table_inputs(&self) -> [TableInput; N] {
        let outcomes = self.outcomes();
        [self.node_input(outcomes[0]), self.train_input(outcomes[1])]
    }


    fn node_input(&self, outcome: Outcome) -> TableInput {
        if let Outcome::Unavailable { reason } = outcome {
            return unavailable(reason).into();
        }
        if self
            .parts
            .iter()
            .any(|part| part.nodes.outcome.len() > part.nodes.rows.len())
        {
            return unavailable("walker row count exceeds allocated buffer").into();
        }
        let mut rows = Vec::new();
        if reserve(&mut rows, outcome.len()).is_err() {
            return unavailable("collector allocation failed").into();
        }
        for part in &self.parts {
            let Some(source) = part.nodes.rows.get(..part.nodes.outcome.len()) else {
                return unavailable("walker row count exceeds allocated buffer").into();
            };
            let Some(paths) = part.paths.first.get(..part.paths.len) else {
                return unavailable("supply paths exceed captured arena").into();
            };
            for row in source {
                let Some(path) = row
                    .route
                    .start
                    .checked_add(row.route.len)
                    .and_then(|end| paths.get(row.route.start..end))
                else {
                    return unavailable("supply route exceeds captured path arena").into();
                };
                rows.push((row, path));
            }
        }
        table::<tables::SupplyNodes, _>(outcome, &rows, |(r, path)| SupplyNodeRow {
            country: r.country,
            index: r.index,
            province: r.province,
            kind: r.kind,
            flag: r.flag,
            available: r.available,
            consumed: r.consumed,
            parent: r.parent,
            route_from: r.route.from,
            route_to: r.route.to,
            break_after: r.route.break_after,
            path: owned_vec(copy_vec(path)),
        })
        .into()
    }

    fn train_input(&self, outcome: Outcome) -> TableInput {
        if let Outcome::Unavailable { reason } = outcome {
            return unavailable(reason).into();
        }
        let trains = &self.trains;
        let Some(rows) = trains.countries.rows.get(..outcome.len()) else {
            return unavailable("walker row count exceeds allocated buffer").into();
        };
        let (Some(entries), Some(access), Some(spans)) = (
            trains.entries.first.get(..trains.entries.len),
            trains.access.first.get(..trains.access.len),
            trains.access_runs.first.get(..trains.access_runs.len),
        ) else {
            return unavailable("train payload exceeds captured arena").into();
        };
        let access_of = |r: &ccountry_supply_system::TrainRow| {
            let runs = spans.get(r.runs_start..r.runs_start.checked_add(r.runs_len)?)?;
            let values = access.get(r.values_start..r.values_start.checked_add(r.values_len)?)?;
            let mut end = 0_u64;
            let canonical = runs.iter().enumerate().all(|(index, [start, len])| {
                let fits = *len != 0
                    && (index == 0 || u64::from(*start) > end)
                    && u64::from(*start) + u64::from(*len) <= u64::from(r.access_count);
                end = u64::from(*start) + u64::from(*len);
                fits
            });
            (canonical && runs.iter().map(|[_, len]| *len as usize).sum::<usize>() == values.len())
                .then_some((runs, values))
        };
        if rows.iter().any(|r| {
            r.entries_start
                .checked_add(r.entries_len)
                .is_none_or(|end| end > entries.len())
                || access_of(r).is_none()
        }) {
            return unavailable("train row exceeds captured payload arena").into();
        }
        let sparse_access = |r: &ccountry_supply_system::TrainRow| {
            let (runs, mut values) = access_of(r).expect("checked above");
            SparseBytes {
                len: r.access_count,
                runs: owned_vec(collect_vec(runs.iter().map(|[start, len]| {
                    let (head, rest) = values.split_at(*len as usize);
                    values = rest;
                    ByteRun {
                        start: *start,
                        bytes: owned_vec(copy_vec(head)),
                    }
                }))),
            }
        };
        table::<tables::TrainInventory, _>(outcome, rows, |r| TrainInventoryRow {
            country: r.country,
            node_count: r.node_count,
            allocations: owned_vec(collect_vec(
                entries[r.entries_start..r.entries_start + r.entries_len]
                    .iter()
                    .map(|e| TrainAllocation {
                        variant: e.variant,
                        count: e.count,
                    }),
            )),
            controller_access: sparse_access(r),
            allocated_trucks: Recorded::Value(r.allocated_trucks),
            required_trucks_raw: Recorded::Value(r.required_trucks_raw),
            required_trains: Recorded::Value(r.required_trains),
        })
        .into()
    }
}
