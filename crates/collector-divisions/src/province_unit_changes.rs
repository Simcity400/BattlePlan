use collector_certificates::dirty_set::{Dirty, DirtySet};
use collector_hooks::hook::Hook;
use engine_mutations::province_unit_mutations::MUTATIONS;
use engine_native_memory::Memory;
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

const SITES: usize = MUTATIONS.len();
static DOMAIN: Domain = Domain::new();
static ORIGINAL: [AtomicUsize; SITES] = [const { AtomicUsize::new(0) }; SITES];
static READS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static SLOTS: AtomicUsize = AtomicUsize::new(0);

pub struct Domain {
    provinces: DirtySet,
    calls: [AtomicU64; SITES],
    unnamed: AtomicU64,
}

impl Domain {
    pub const fn new() -> Self {
        Self {
            provinces: DirtySet::new(),
            calls: [const { AtomicU64::new(0) }; SITES],
            unnamed: AtomicU64::new(0),
        }
    }

    pub fn notify(&self, site: usize, id: Option<usize>) -> Dirty<'_> {
        self.calls[site].fetch_add(1, Ordering::Relaxed);
        match id {
            Some(id) => self.provinces.notify(id),
            None => {
                self.unnamed.fetch_add(1, Ordering::Relaxed);
                self.provinces.notify_every()
            }
        }
    }


}

pub trait Changes: Sync {
    fn take(&self, visit: &mut dyn FnMut(usize)) -> Option<u64>;
}

impl Changes for Domain {
    fn take(&self, visit: &mut dyn FnMut(usize)) -> Option<u64> {
        self.provinces.take(visit)
    }
}

pub struct Observer;
impl Changes for Observer {
    fn take(&self, visit: &mut dyn FnMut(usize)) -> Option<u64> {
        DOMAIN.take(visit)
    }
}

pub const CARRY: bool = cfg!(feature = "province_unit_changes");

fn province_id(province: usize) -> Option<usize> {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    province
        .checked_add(engine_native::cprovince::ID)
        .and_then(|address| engine_native_memory::read::<u32>(&memory, address))
        .filter(|&id| id != 0)
        .map(|id| id as usize)
}

pub fn active() -> usize {
    DOMAIN.provinces.active()
}

pub fn boundary(invalidate: bool) {
    DOMAIN.provinces.boundary(invalidate);
}

pub fn presize() {
    let slots = SLOTS.load(Ordering::Relaxed);
    if slots != 0 {
        DOMAIN.provinces.offer(slots);
    }
}

pub fn collect() {
    DOMAIN.provinces.collect();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub reused: u64,
    pub read: u64,
    pub quiet: bool,
    pub full: bool,
}

pub fn record(counts: &Counts, slots: Option<usize>) {
    for (target, value) in READS.iter().zip([
        counts.reused,
        counts.read,
        u64::from(counts.quiet),
        u64::from(counts.full),
    ]) {
        target.fetch_add(value, Ordering::Relaxed);
    }
    if let Some(slots) = slots {
        SLOTS.store(slots, Ordering::Relaxed);
    }
}

pub struct Hooks {
    hooks: Vec<Hook>,
}
impl Hooks {
    /// # Safety
    /// `base` identifies the authenticated executable in this process. The caller owns these sites
    /// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
    pub unsafe fn new(_memory: &impl Memory, base: usize) -> Result<Self, &'static str> {
        let mut hooks = Vec::new();
        let mut located = [(0, [0; 16]); SITES];
        if CARRY
            && MUTATIONS.iter().zip(&mut located).all(|(site, slot)| {
                collector_hooks::located_hook(base, site.rva)
                    .map(|code| *slot = code)
                    .is_ok()
            })
        {
            let callbacks: [usize; SITES] = [
                add_unit as *const () as usize,
                remove_unit as *const () as usize,
            ];
            for (index, &(at, original)) in located.iter().enumerate() {
                let hook = unsafe { Hook::new(at, callbacks[index], original) }
                    .map_err(|_| "native hook construction failed")?;
                ORIGINAL[index].store(hook.trampoline(), Ordering::Release);
                hooks.push(hook);
            }
        }
        Ok(Self { hooks })
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        if !enabled {
            DOMAIN.provinces.set_enabled(false);
        }
        if !Hook::set_family_enabled_shared(&mut self.hooks, enabled)
            .map_err(|_| "native hook state change failed")?
        {
            return Ok(false);
        }
        DOMAIN
            .provinces
            .set_enabled(enabled && !self.hooks.is_empty());
        Ok(true)
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.hooks.iter().flat_map(Hook::executable_ranges)
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: like each Hook's relay, the bitmaps are dropped only once
        // the hooks were never enabled, or were removed and drained after
        // the last capture.
        unsafe { DOMAIN.provinces.release() };
    }
}

macro_rules! callback {
    ($name:ident, $site:expr) => {
        unsafe extern "system" fn $name(
            province: usize,
            unit: usize,
            third: usize,
            fourth: usize,
        ) -> usize {
            let timing = collector_timing::hook_timing::enter(
                collector_timing::hook_timing::Family::ProvinceUnitChanges,
            );
            let _mark = DOMAIN.notify($site, province_id(province));
            let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
                unsafe { std::mem::transmute(ORIGINAL[$site].load(Ordering::Acquire)) };
            timing.original(|| unsafe { original(province, unit, third, fourth) })
        }
    };
}
callback!(add_unit, 0);
callback!(remove_unit, 1);
