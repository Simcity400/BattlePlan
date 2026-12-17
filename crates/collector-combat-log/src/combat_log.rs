use crate::{
    clock::qpc, slicing::SliceSelection, table_capture::CaptureRows, table_conversion::table,
};
use engine_allocation as allocation;
use engine_land_inputs::{
    ncombat_log_cequipment_loss::month_bucket, ncombat_log_cmanager as native,
};
use engine_native_memory::{Memory, walk::Outcome};
use engine_resources::clend_lease_exchange as lend_lease;
use replay_data::{
    cadence::SKIPPED_REASON, cadence::STAGGER_PERIOD, cadence::should_walk,
    rows::CombatLogEquipmentRow, rows::CombatLogStateRow, rows::LendLeaseEquipmentRow,
    rows::TableId, rows::tables,
};
use replay_frame::frame::TableView;
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

pub const N: usize = 3 + crate::history_capture::N;
pub const TABLES: [TableId; N] = [
    TableId::CombatLogEquipment,
    TableId::CombatLogState,
    TableId::LendLeaseEquipment,
    TableId::CombatLogGroups,
    TableId::CombatLogMonths,
    TableId::CombatLogManpower,
    TableId::CombatLogTemplates,
    TableId::CombatLogReferences,
    TableId::CombatLogBattles,
    TableId::CombatLogEnemyEquipment,
    TableId::CombatLogBattleSides,
    TableId::CombatLogBattleEquipment,
    TableId::CombatLogBattleModifiers,
    TableId::CombatLogBattleCountries,
];

pub(crate) fn release_retained_history() {
    with_store(|store| {
        store.retained = crate::history_capture::State::new();
        store.countries = Vec::new();
    });
    crate::history_capture::release_conversion();
}

pub const PRUNE_HOUR: i32 = 23;

pub const RETAIN_HOURS: i32 = 24;
const NEVER: i32 = i32::MIN;

#[derive(Clone, Copy)]
struct Final {
    row: native::Row,
    published: Option<i32>,
}

struct Store {
    retained: crate::history_capture::State,
    signal: Option<i64>,
    hour: Option<i32>,
    finals: Vec<Final>,
    countries: Vec<CountryRead>,
}

struct CountryRead {
    country: u32,
    last_whole: i32,
    visited: i32,
    sealed: native::SealedMonths,
}

#[derive(Clone, Copy, serde::Serialize)]
pub(crate) struct AuditDifference {
    hour: i32,
    country: u32,
    group: u32,
    kind: u8,
    date: i32,
}

static LAST_SEALED_MONTH_DIFFERENCE: Mutex<Option<AuditDifference>> = Mutex::new(None);

pub(crate) fn last_sealed_month_difference() -> Option<AuditDifference> {
    *lock(&LAST_SEALED_MONTH_DIFFERENCE)
}

impl Store {
    fn country(&mut self, country: u32) -> Result<&mut CountryRead, &'static str> {
        let index = match self
            .countries
            .binary_search_by_key(&country, |read| read.country)
        {
            Ok(i) => i,
            Err(i) => {
                allocation::reserve(&mut self.countries, 1)
                    .map_err(|_| "combat log country history allocation failed")?;
                self.countries.insert(
                    i,
                    CountryRead {
                        country,
                        last_whole: NEVER,
                        visited: NEVER,
                        sealed: native::SealedMonths::default(),
                    },
                );
                i
            }
        };
        Ok(&mut self.countries[index])
    }
}

const EMPTY_STORE: Store = Store {
    retained: crate::history_capture::State::new(),
    signal: None,
    hour: None,
    finals: Vec::new(),
    countries: Vec::new(),
};

static STORE: Mutex<Store> = Mutex::new(EMPTY_STORE);
static FORGET: AtomicBool = AtomicBool::new(false);


fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with_store<R>(visit: impl FnOnce(&mut Store) -> R) -> R {
    visit(&mut lock(&STORE))
}

fn take_forget() -> bool {
    FORGET.swap(false, Ordering::AcqRel)
}

pub fn forget_reads() {
    FORGET.store(true, Ordering::Release);
}

/// # Safety
/// Caller holds hourly capture admission (or test lock) as the sole prune-log consumer while prune
/// storage stays live.
unsafe fn drain_prune_log(signal: i64, output: &mut Vec<native::Row>) -> bool {
    // SAFETY: Caller holds hourly capture admission as the sole prune-log consumer.
    unsafe { crate::combat_log_prune::drain(signal, output) }.is_ok()
}


fn needs_all(last: i32, hour: i32) -> bool {
    last == NEVER || last > hour || month_bucket(last) < month_bucket(hour).saturating_sub(1)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    lend_lease: usize,
}

collector_primitives::capacity_max!(Capacities { rows, lend_lease });
impl Capacities {
    /// # Safety
    /// Run only during attach or the active session's serial sizing pass against the authenticated
    /// session image, while combat-log observer storage remains live and teardown is excluded.
    pub unsafe fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let writers =
            engine_land_inputs::combat_log_events::noncombat_writer_demand(memory, base, state);
        if let Ok(demand) = writers {
            crate::history_events::prepare_noncombat(demand);
        }
        let logs = native::row_demand(memory, base, state);
        let lend = lend_lease::row_demand(memory, base, state);
        if let Ok(rows) = logs {
            crate::country_scale::raise(&mut self.rows, rows);
            crate::combat_log_prune::prepare(rows);
        }
        if let Ok(rows) = lend {
            crate::country_scale::raise(&mut self.lend_lease, rows);
        }
        logs.and(lend).and(writers).map(|_| ())
    }
}

pub struct Captured {
    retained: crate::history_capture::Captured,
    rows: CaptureRows<native::Row>,
    lend_lease: CaptureRows<lend_lease::Row>,
    viewing: Result<i32, &'static str>,
    prune_observed: bool,
    selection: SliceSelection,
    memo: native::VariantMemo,
    signal: i64,
    drained: Vec<native::Row>,
}

const VIEWING_UNREAD: &str = "viewing country unreadable";

impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.rows
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
        self.lend_lease
            .fail(super::failed_capture(TABLES[2], hour, force_full, reason));
        self.retained.fail(reason);
        self.viewing = Err(reason);
    }
    pub fn vacant() -> Self {
        Self {
            retained: crate::history_capture::Captured::new(),
            rows: CaptureRows::new(0),
            lend_lease: CaptureRows::new(0),
            viewing: Err(VIEWING_UNREAD),
            prune_observed: false,
            selection: SliceSelection::new(),
            memo: native::VariantMemo::default(),
            signal: 0,
            drained: Vec::new(),
        }
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            retained: crate::history_capture::Captured::new(),
            rows: CaptureRows::new(capacity.rows),
            lend_lease: CaptureRows::new(capacity.lend_lease),
            viewing: Err(VIEWING_UNREAD),
            prune_observed: false,
            selection: SliceSelection::new(),
            memo: native::VariantMemo::default(),
            signal: 0,
            drained: Vec::new(),
        }
    }
    pub fn reset(&mut self) {
        self.retained
            .reset("combat log history acquisition pending");
        self.rows.reset();
        self.lend_lease.reset();
        self.viewing = Err(VIEWING_UNREAD);
        self.prune_observed = false;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.retained.allocated_bytes()
            + self.rows.allocated_bytes()
            + self.lend_lease.allocated_bytes()
            + self.memo.allocated_bytes()
            + self.drained.capacity() * size_of::<native::Row>()
    }
    pub fn release_transient(&mut self) {
        self.retained.release_transient();
        const DRAINED_CAP: usize = 4_096;
        if self.drained.capacity() > DRAINED_CAP {
            self.drained = Vec::new();
        }
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.rows.grow(&mut capacity.rows);
        self.lend_lease.grow(&mut capacity.lend_lease);
    }

    pub fn selection(&self) -> &SliceSelection {
        &self.selection
    }

    pub fn prepare_hour(&mut self, hour: i32, force_full: bool) {
        self.selection.reset(hour, force_full);
    }

    pub fn set_signal(&mut self, signal: i64) {
        self.signal = signal;
    }

    /// # Safety
    /// Caller holds hourly capture admission for the active session (or exclusive fixture control)
    /// while the history-events lane stays live and teardown is excluded.
    pub unsafe fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> [u64; N] {
        self.reset();
        self.selection.reset(hour, force_full);
        let (state_cost, log_cost) = with_store(|store| {
            let state_cost = {
                let _reads = crate::read_accounting::table(TABLES[1]);
                let started = qpc();
                self.viewing = native::viewing_country(memory, game_state).ok_or(VIEWING_UNREAD);
                // SAFETY: Caller holds hourly capture admission as the sole combat-log consumer.
                self.prune_observed = unsafe { self.begin(store, hour, force_full) };
                qpc().saturating_sub(started).max(0) as u64
            };
            let log_cost = {
                let _reads = crate::read_accounting::table(TABLES[0]);
                let started = qpc();
                store.retained.acquire(memory, base, game_state);
                store.retained.snapshot(&mut self.retained);
                self.rows.outcome =
                    self.read_log(store, memory, base, game_state, hour, force_full);
                qpc().saturating_sub(started).max(0) as u64
            };
            (state_cost, log_cost)
        });
        let lend_lease_cost = if should_walk(TABLES[2], hour, force_full) {
            let _reads = crate::read_accounting::table(TABLES[2]);
            let started = qpc();
            self.lend_lease.outcome =
                lend_lease::walk(memory, base, game_state, &mut self.lend_lease.rows);
            qpc().saturating_sub(started).max(0) as u64
        } else {
            self.lend_lease.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
            0
        };
        let mut costs = [0; N];
        costs[..3].copy_from_slice(&[log_cost, state_cost, lend_lease_cost]);
        costs
    }

    /// # Safety
    /// Caller holds hourly capture admission as the sole combat-log consumer while prune storage
    /// stays live.
    unsafe fn begin(&mut self, store: &mut Store, hour: i32, force_full: bool) -> bool {
        let new_session =
            store.signal != Some(self.signal) || store.hour.is_some_and(|last| hour < last);
        let discontinuity =
            new_session || store.hour.and_then(|last| last.checked_add(1)) != Some(hour);
        if new_session {
            store.signal = Some(self.signal);
            store.finals.clear();
        }
        store.hour = Some(hour);
        let forget = take_forget();
        store
            .retained
            .begin(self.signal, force_full || forget || new_session);
        if forget || discontinuity {
            store.countries.clear();
        }
        if forget || force_full {
            for kept in &mut store.finals {
                kept.published = None;
            }
        }
        store.finals.retain(|kept| {
            kept.published.is_none_or(|published| {
                (published..published.saturating_add(RETAIN_HOURS)).contains(&hour)
            })
        });
        self.drained.clear();
        // SAFETY: Caller holds hourly capture admission as the sole prune-log consumer.
        let observed = unsafe { drain_prune_log(self.signal, &mut self.drained) };
        if allocation::reserve(&mut store.finals, self.drained.len()).is_err() {
            return false;
        }
        store.finals.extend(self.drained.iter().map(|&row| Final {
            row,
            published: None,
        }));
        observed
    }

    fn read_log(
        &mut self,
        store: &mut Store,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> Outcome {
        for kept in store.finals.iter().filter(|kept| kept.published.is_none()) {
            self.selection.select(kept.row.country);
        }
        if !force_full && hour.rem_euclid(STAGGER_PERIOD) == PRUNE_HOUR {
            let selection = &mut self.selection;
            if let Err(reason) =
                native::countries_with_deleted_groups(memory, base, game_state, |country| {
                    selection.select(country);
                })
            {
                return Outcome::Unavailable { reason };
            }
        }
        if crate::allocation::failed() {
            return Outcome::Unavailable {
                reason: "collector allocation failed",
            };
        }
        let selection = &self.selection;
        let outcome = native::walk_prepared(
            memory,
            base,
            game_state,
            store,
            |store, country| {
                if !selection.contains(country) {
                    return Ok(None);
                }
                let read = store.country(country)?;
                read.visited = hour;
                let whole = force_full || needs_all(read.last_whole, hour);
                if whole {
                    read.last_whole = hour;
                }
                Ok(Some(native::Months::Retaining {
                    whole,
                    sealed: &mut read.sealed,
                }))
            },
            &mut self.rows.rows,
            &mut self.memo,
        );
        store.countries.retain_mut(|read| {
            if let Some((group, kind, date)) = read.sealed.audit_difference.take() {
                *lock(&LAST_SEALED_MONTH_DIFFERENCE) = Some(AuditDifference {
                    hour,
                    country: read.country,
                    group,
                    kind,
                    date,
                });
            }
            read.visited == hour || !selection.contains(read.country)
        });
        let Outcome::Rows { len } = outcome else {
            store.countries.clear();
            return outcome;
        };
        let pending = store
            .finals
            .iter()
            .filter(|kept| kept.published.is_none())
            .count();
        let Some(required) = len.checked_add(pending) else {
            return Outcome::Unavailable {
                reason: "combat log final row demand overflow",
            };
        };
        if let Err(reason) =
            engine_native_memory::walk::Buffer::Growing(&mut self.rows.rows).ensure(required)
        {
            return Outcome::Unavailable { reason };
        }
        let mut at = len;
        for kept in store
            .finals
            .iter_mut()
            .filter(|kept| kept.published.is_none())
        {
            self.rows.rows[at] = kept.row;
            kept.published = Some(hour);
            at += 1;
        }
        Outcome::Rows { len: at }
    }

    pub fn outcomes(&self) -> [Outcome; N] {
        let ordinary = [
            self.rows.outcome,
            match self.viewing {
                Ok(_) => Outcome::Rows { len: 1 },
                Err(reason) => Outcome::Unavailable { reason },
            },
            self.lend_lease.outcome,
        ];
        let retained = self.retained.outcomes();
        std::array::from_fn(|i| if i < 3 { ordinary[i] } else { retained[i - 3] })
    }

    fn ordinary_tables(&self) -> [TableView; 3] {
        let state = self.viewing.map(|viewing_country_raw| CombatLogStateRow {
            viewing_country_raw,
            prune_observed: u8::from(self.prune_observed),
        });
        [
            table::<tables::CombatLogEquipment, _>(self.rows.outcome, &self.rows.rows, |row| {
                CombatLogEquipmentRow {
                    country: row.country,
                    group: row.group,
                    kind: row.kind,
                    month: row.month,
                    variant: row.variant,
                    date: row.date,
                    amount_raw: row.amount_raw,
                }
            }),
            match state {
                Ok(row) => table::<tables::CombatLogState, _>(
                    Outcome::Rows { len: 1 },
                    std::slice::from_ref(&row),
                    Clone::clone,
                ),
                Err(reason) => table::<tables::CombatLogState, _>(
                    Outcome::Unavailable { reason },
                    &[] as &[CombatLogStateRow],
                    Clone::clone,
                ),
            },
            table::<tables::LendLeaseEquipment, _>(
                self.lend_lease.outcome,
                &self.lend_lease.rows,
                |row| LendLeaseEquipmentRow {
                    giver: row.giver,
                    exchange: row.exchange,
                    kind: row.kind,
                    variant: row.variant,
                    receiver: row.receiver,
                    amount_raw: row.amount_raw,
                },
            ),
        ]
    }
    pub fn table_inputs(
        &self,
        projection: Option<&mut collector_projection::projection::Projection<'_>>,
    ) -> [replay_frame::frame::TableInput; N] {
        let mut ordinary = self.ordinary_tables().into_iter();
        let mut retained = self.retained.inputs(projection).into_iter();
        std::array::from_fn(|i| {
            if i < 3 {
                replay_frame::frame::TableInput::Sampled(ordinary.next().unwrap())
            } else {
                retained.next().unwrap()
            }
        })
    }
    pub fn tables(&self) -> [TableView; N] {
        let mut ordinary = self.ordinary_tables().into_iter();
        let mut retained = self.retained.tables().into_iter();
        std::array::from_fn(|i| {
            if i < 3 {
                ordinary.next().unwrap()
            } else {
                retained.next().unwrap()
            }
        })
    }
}
