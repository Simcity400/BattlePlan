use collector_division_parts::attack_stats::ArmyStatStore;
use collector_workers::acquisition::lock_unpoisoned;
use std::{
    ops::{Deref, DerefMut},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

struct State {
    store: Option<Box<ArmyStatStore>>,
    latest: u64,
    spares: Vec<Box<ArmyStatStore>>,
}

struct Shared {
    state: Mutex<State>,
    daily_refresh: AtomicBool,
    spare_bytes: AtomicU64,
}

#[derive(Clone)]
pub struct Slot(engine_allocation::SharedBox<Shared>);

impl Slot {
    pub fn new(store: Box<ArmyStatStore>) -> std::io::Result<Self> {
        engine_allocation::shared(Shared {
            state: Mutex::new(State {
                store: Some(store),
                latest: 0,
                spares: Vec::new(),
            }),
            daily_refresh: AtomicBool::new(true),
            spare_bytes: AtomicU64::new(0),
        })
        .map(Self)
    }
    pub fn prepare_hour(&self, hour: i32, force_full: bool) {
        if force_full
            || replay_data::cadence::Cadence::Daily(
                replay_data::cadence::DIVISION_STATUS_DAILY_SLOT,
            )
            .is_refresh(hour)
        {
            self.0.daily_refresh.store(true, Ordering::Release);
        }
    }
    pub fn take(&self) -> Option<Loan> {
        let mut state = lock_unpoisoned(&self.0.state);
        state.latest += 1;
        let id = state.latest;
        let returned = state.store.take();
        let fresh = returned.is_none();
        let spare = if fresh { state.spares.pop() } else { None };
        drop(state);
        if let Some(spare) = &spare {
            self.0.spare_bytes
                .fetch_sub(spare.allocated_bytes() as u64, Ordering::Relaxed);
        }
        let mut held = match returned.or(spare) {
            Some(store) => store,
            None => engine_allocation::boxed(ArmyStatStore::new()).ok()?,
        };
        held.daily_progress(self.0.daily_refresh.swap(false, Ordering::AcqRel) || fresh);
        Some(Loan {
            store: Some(held),
            owner: self.clone(),
            complete: false,
            id,
        })
    }
    pub fn spare_bytes(&self) -> u64 {
        self.0.spare_bytes.load(Ordering::Relaxed)
    }
    fn give_back(&self, id: u64, mut store: Box<ArmyStatStore>) {
        let mut state = lock_unpoisoned(&self.0.state);
        if id == state.latest {
            debug_assert!(state.store.is_none(), "one latest presentation store");
            state.store = Some(store);
            let spares = std::mem::take(&mut state.spares);
            drop(state);
            self.0.spare_bytes.store(0, Ordering::Relaxed);
            drop(spares);
            return;
        }
        store.forget();
        if engine_allocation::advisory(|| engine_allocation::reserve(&mut state.spares, 1)).is_ok() {
            self.0.spare_bytes
                .fetch_add(store.allocated_bytes() as u64, Ordering::Relaxed);
            state.spares.push(store);
        }
    }
}
pub struct Loan {
    store: Option<Box<ArmyStatStore>>,
    owner: Slot,
    complete: bool,
    id: u64,
}
impl Loan {
    pub fn complete(&mut self) {
        self.complete = true;
    }
    pub fn prepare_return(&mut self) {
        if !self.complete {
            self.forget();
            self.complete = true;
        }
    }
}
impl Deref for Loan {
    type Target = ArmyStatStore;
    fn deref(&self) -> &Self::Target {
        self.store.as_deref().unwrap()
    }
}
impl DerefMut for Loan {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.store.as_deref_mut().unwrap()
    }
}
impl Drop for Loan {
    fn drop(&mut self) {
        self.prepare_return();
        if let Some(store) = self.store.take() {
            self.owner.give_back(self.id, store);
        }
    }
}
