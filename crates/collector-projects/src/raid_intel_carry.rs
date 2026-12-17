use engine_native_memory::country_identity::Country;
use engine_raid_inputs::{raid_intel_inputs::Carry, raid_intel_inputs::RawAnswer};
use std::sync::{
    Mutex, MutexGuard, TryLockError,
    atomic::{AtomicU64, Ordering::Relaxed},
};

type Certificate = (u64, u64);

static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static STORE: Mutex<Store> = Mutex::new(Store { held: Vec::new() });

pub trait Certificates {
    fn certificate(&self, country: usize) -> Option<Certificate>;
}

pub struct Observer;
impl Certificates for Observer {
    fn certificate(&self, country: usize) -> Option<Certificate> {
        crate::naval_tree_changes::sequence(country)
    }
}

#[derive(Clone, Copy)]
struct Held {
    id: u32,
    pointer: usize,
    header: [u8; 16],
    certificate: Certificate,
    answers: [RawAnswer; 2],
}

pub struct Store {
    held: Vec<Option<Held>>,
}


impl Store {

    fn get(&self, country: &Country) -> Option<&Held> {
        self.held
            .get(country.canonical_slot as usize)
            .and_then(Option::as_ref)
    }
}

struct Pending {
    pointer: usize,
    certificate: Option<Certificate>,
}

pub struct Walk<'a, C: Certificates> {
    store: MutexGuard<'a, Store>,
    certificates: &'a C,
    pending: Option<Pending>,
    receivers: u64,
    carried: u64,
    read: u64,
}

pub fn begin() -> Option<Walk<'static, Observer>> {
    if !cfg!(feature = "raid_intel_changes") {
        return None;
    }
    Walk::begin_in(&STORE, &Observer)
}

impl<'a, C: Certificates> Walk<'a, C> {
    pub fn begin_in(store: &'a Mutex<Store>, certificates: &'a C) -> Option<Self> {
        let store = match store.try_lock() {
            Ok(store) => store,
            Err(TryLockError::Poisoned(poisoned)) => {
                let mut store = poisoned.into_inner();
                store.held.clear();
                store
            }
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(Self {
            store,
            certificates,
            pending: None,
            receivers: 0,
            carried: 0,
            read: 0,
        })
    }

    pub fn finish(mut self, complete: bool) {
        if !complete {
            self.store.held.clear();
            COUNTS[2].fetch_add(1, Relaxed);
        }
        for (target, value) in COUNTS.iter().zip([self.carried, self.read]) {
            target.fetch_add(value, Relaxed);
        }
        crate::naval_tree_changes::raid_intel(self.receivers as usize);
    }

    fn hold(&mut self, country: &Country, held: Option<Held>) {
        let slot = country.canonical_slot as usize;
        let stored = &mut self.store.held;
        if slot >= stored.len() {
            let additional = slot + 1 - stored.len();
            if held.is_none() || engine_allocation::reserve(stored, additional).is_err() {
                return;
            }
            stored.resize(slot + 1, None);
        }
        stored[slot] = held;
    }
}

impl<C: Certificates> Carry for Walk<'_, C> {
    fn held(&mut self, country: &Country, header: &[u8; 16]) -> Option<[RawAnswer; 2]> {
        self.receivers += 1;
        let certificate = self.certificates.certificate(country.pointer);
        let carryable = self.store.get(country).filter(|held| {
            certificate == Some(held.certificate)
                && held.pointer == country.pointer
                && held.id == country.id
                && held.header == *header
        });
        if let Some(held) = carryable {
            self.carried += 1;
            self.pending = None;
            return Some(held.answers);
        }
        self.pending = Some(Pending {
            pointer: country.pointer,
            certificate,
        });
        None
    }

    fn read(&mut self, country: &Country, header: &[u8; 16], answers: [RawAnswer; 2]) {
        let Some(pending) = self
            .pending
            .take()
            .filter(|pending| pending.pointer == country.pointer)
        else {
            return;
        };
        self.read += 1;
        let steady = pending.certificate.filter(|&certificate| {
            self.certificates.certificate(country.pointer) == Some(certificate)
        });
        let held = steady.map(|certificate| Held {
            id: country.id,
            pointer: country.pointer,
            header: *header,
            certificate,
            answers,
        });
        self.hold(country, held);
    }
}
