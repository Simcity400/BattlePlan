use super::*;

static WRITERS: OnceLock<Mutex<State>> = OnceLock::new();
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Footprint {
    Design,
    Identity,
    Ancestry,
    Lifetime,
}
struct Claim {
    thread: u32,
    count: usize,
    writers: usize,
    identities: usize,
    ancestry: usize,
    lifetime: usize,
    conflicted: bool,
    dependency_conflicted: bool,
}
#[derive(Default)]
struct PointerHasher(u64);

impl std::hash::Hasher for PointerHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = self.0.wrapping_mul(0x517c_c1b7_2722_0a95) ^ u64::from(byte);
        }
    }
    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.0 = (value as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

type PointerBuildHasher = std::hash::BuildHasherDefault<PointerHasher>;

#[derive(Default)]
struct State {
    claims: HashMap<usize, Claim, PointerBuildHasher>,
    required: usize,
    ancestry: usize,
    lifetime: usize,
}
pub(super) fn prepare(population: usize) -> Result<(), &'static str> {
    prepare_with(population, || {})
}
fn prepare_with(population: usize, before_growth: impl FnOnce()) -> Result<(), &'static str> {
    let writers = WRITERS.get_or_init(|| Mutex::new(State::default()));
    let mut state = writers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if DESIGN_GATE.any_active() || !state.claims.is_empty() {
        return Err("variant receiver claims have a running writer");
    }
    let required = population.max(state.required);
    let replacement = if state.claims.capacity() < required {
        drop(state);
        before_growth();
        let mut claims = HashMap::with_hasher(PointerBuildHasher::default());
        engine_allocation::reserve_map(&mut claims, required)
            .map_err(|_| "variant receiver claim allocation failed")?;
        state = writers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if DESIGN_GATE.any_active() || !state.claims.is_empty() {
            drop(state);
            return Err("variant receiver claims have a running writer");
        }
        if claims.capacity() < population.max(state.required) {
            drop(state);
            return Err("variant receiver claim demand changed during preparation");
        }
        Some(claims)
    } else {
        None
    };
    state.ancestry = 0;
    state.lifetime = 0;
    let replaced = replacement.map(|claims| std::mem::replace(&mut state.claims, claims));
    drop(state);
    drop(replaced);
    Ok(())
}
pub(super) fn release() {
    if let Some(state) = WRITERS.get() {
        *state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = State::default();
    }
}
fn room(state: &mut State, additional: usize) -> bool {
    state.required = state
        .required
        .max(state.claims.len().saturating_add(additional));
    let additional = state.required.saturating_sub(state.claims.len());
    if state.required > state.claims.capacity()
        && engine_allocation::advisory(|| engine_allocation::reserve_map(&mut state.claims, additional))
            .is_err()
    {
        CLAIM_CAPACITY_REFUSALS.fetch_add(1, Ordering::Relaxed);
        unobserved!();
        return false;
    }
    true
}
fn claim(state: &mut State, pointer: usize, thread: u32, footprint: Footprint) -> bool {
    let mut conflicted = false;
    if !state.claims.is_empty() {
        conflicted = state.claims.get_mut(&0).is_some_and(|claim| {
            claim.conflicted |= claim.thread != thread;
            claim.dependency_conflicted |= claim.thread != thread;
            claim.conflicted
        });
        if pointer == 0
            || (footprint == Footprint::Ancestry && state.lifetime != 0)
            || (footprint == Footprint::Lifetime && state.ancestry != 0)
        {
            for claim in state.claims.values_mut() {
                if (claim.thread != thread || claim.conflicted || claim.identities != 0)
                    && (pointer == 0
                        || (footprint == Footprint::Ancestry && claim.lifetime != 0)
                        || (footprint == Footprint::Lifetime && claim.ancestry != 0))
                {
                    claim.conflicted = true;
                    claim.dependency_conflicted = true;
                    conflicted = true;
                }
            }
        }
    }
    let claim = state.claims.entry(pointer).or_insert(Claim {
        thread,
        count: 0,
        writers: 0,
        identities: 0,
        ancestry: 0,
        lifetime: 0,
        conflicted: false,
        dependency_conflicted: false,
    });
    if footprint == Footprint::Identity {
        claim.dependency_conflicted |=
            conflicted || (claim.lifetime != 0 && claim.thread != thread);
        claim.identities += 1;
    } else {
        if claim.writers == 0 {
            claim.thread = thread;
        }
        claim.conflicted |= conflicted
            || claim.thread != thread
            || (footprint == Footprint::Lifetime && claim.identities != 0);
        claim.dependency_conflicted |= conflicted
            || (claim.conflicted && (footprint == Footprint::Lifetime || claim.lifetime != 0));
        claim.writers += 1;
    }
    claim.count += 1;
    claim.ancestry += usize::from(footprint == Footprint::Ancestry);
    claim.lifetime += usize::from(footprint == Footprint::Lifetime);
    let admitted = if footprint == Footprint::Identity {
        !claim.dependency_conflicted
    } else {
        !claim.conflicted
    };
    state.ancestry += usize::from(footprint == Footprint::Ancestry);
    state.lifetime += usize::from(footprint == Footprint::Lifetime);
    state.required = state.required.max(state.claims.len());
    admitted
}
pub(super) struct Flight {
    pointers: [Option<(usize, Footprint)>; 2],
    thread: u32,
    admitted: bool,
}
pub(super) fn enter(pointer: usize, other: Option<usize>, footprint: Footprint) -> Option<Flight> {
    let Some(state) = WRITERS.get() else {
        unknown_receiver!();
        return None;
    };
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let mut state = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let other = other.filter(|other| *other != pointer);
    if state.required > state.claims.capacity()
        || state.claims.capacity() - state.claims.len() < 1 + usize::from(other.is_some())
    {
        let additional = usize::from(!state.claims.contains_key(&pointer))
            + usize::from(other.is_some_and(|other| !state.claims.contains_key(&other)));
        if !room(&mut state, additional) {
            return None;
        }
    }
    let mut admitted = claim(&mut state, pointer, thread, footprint);
    if let Some(other) = other {
        admitted &= claim(&mut state, other, thread, Footprint::Lifetime);
    }
    if !admitted {
        COMPETING_WRITER_REJECTIONS.fetch_add(1, Ordering::Relaxed);
    }
    Some(Flight {
        pointers: [
            Some((pointer, footprint)),
            other.map(|pointer| (pointer, Footprint::Lifetime)),
        ],
        thread,
        admitted,
    })
}
impl Flight {
    pub(super) fn admitted(&self) -> bool {
        self.admitted
    }
    pub(super) fn extend(&mut self, pointer: usize) {
        let mut state = WRITERS
            .get()
            .unwrap()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.required > state.claims.capacity() || state.claims.len() == state.claims.capacity() {
            let additional = usize::from(!state.claims.contains_key(&pointer));
            if !room(&mut state, additional) {
                self.admitted = false;
                return;
            }
        }
        self.pointers[1] = Some((pointer, Footprint::Design));
        if !claim(&mut state, pointer, self.thread, Footprint::Design) {
            if self.admitted {
                COMPETING_WRITER_REJECTIONS.fetch_add(1, Ordering::Relaxed);
            }
            self.admitted = false;
        }
    }
    pub(super) fn finish_with_dependency(mut self) -> (bool, bool) {
        self.close()
    }
    fn close(&mut self) -> (bool, bool) {
        if self.pointers[0].is_none() {
            return (false, false);
        }
        let pointers = std::mem::take(&mut self.pointers);
        let mut state = WRITERS
            .get()
            .unwrap()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut conflicted = false;
        let mut dependency = false;
        for (pointer, footprint) in pointers.into_iter().flatten() {
            let Some(claim) = state.claims.get_mut(&pointer) else {
                conflicted = true;
                dependency = true;
                unobserved!();
                continue;
            };
            conflicted |= if footprint == Footprint::Identity {
                claim.dependency_conflicted
            } else {
                claim.conflicted
            };
            dependency |= claim.dependency_conflicted;
            claim.count -= 1;
            claim.writers -= usize::from(footprint != Footprint::Identity);
            claim.identities -= usize::from(footprint == Footprint::Identity);
            claim.ancestry -= usize::from(footprint == Footprint::Ancestry);
            claim.lifetime -= usize::from(footprint == Footprint::Lifetime);
            if claim.count == 0 {
                state.claims.remove(&pointer);
            }
            state.ancestry -= usize::from(footprint == Footprint::Ancestry);
            state.lifetime -= usize::from(footprint == Footprint::Lifetime);
        }
        (conflicted, dependency)
    }
}
impl Drop for Flight {
    fn drop(&mut self) {
        self.close();
    }
}
