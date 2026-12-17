use collector_certificates::watch_registry::{Notification, WatchRegistry};
use collector_hooks::hook::Hook;
use engine_executable::build::{BUILD_1_19_4_2, BUILD_1_19_5, BUILD_1_20_1};
use engine_mutations::{
    template_mutations::DATA, template_mutations::MUTATIONS, template_mutations::Receiver,
};
use engine_native_memory::{Memory, read};
use std::{
    mem::ManuallyDrop,
    ops::Range,
    sync::Mutex,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HqSource {
    source: usize,
    requested: u32,
    template: Option<(u64, u64)>,
    holder: Option<(u64, u64)>,
}
static HQ_SOURCES: Mutex<Vec<(usize, HqSource)>> = Mutex::new(Vec::new());
static HQ_SOURCE_BYTES: AtomicUsize = AtomicUsize::new(0);

pub fn track_hq_holder(holder: usize) -> Result<(), &'static str> {
    if holder != 0 {
        let mut sources = HQ_SOURCES
            .lock()
            .map_err(|_| "HQ source certificate store poisoned")?;
        if let Err(at) = sources.binary_search_by_key(&holder, |&(holder, _)| holder) {
            engine_allocation::reserve(&mut *sources, 1)
                .map_err(|_| "HQ source certificate allocation failed")?;
            sources.insert(at, (holder, HqSource::default()));
            HQ_SOURCE_BYTES.store(
                sources.capacity() * size_of::<(usize, HqSource)>(),
                Ordering::Relaxed,
            );
        }
    }
    Ok(())
}
pub fn forget_hq_holder(holder: usize) {
    if let Ok(mut sources) = HQ_SOURCES.lock()
        && let Ok(at) = sources.binary_search_by_key(&holder, |&(holder, _)| holder)
    {
        sources.remove(at);
    }
}

fn same_hq_source(held: HqSource, current: HqSource) -> bool {
    current.template.is_some() && current.holder.is_some() && held == current
}

const SITES: usize = MUTATIONS.len();
const NEW_EQUIPMENT_PERMISSION_SITE: usize = 7;
const UNIT_TYPE_SITE: usize = 23;
const HQ_MANPOWER_SITE: usize = 50;
const HQ_DESTRUCTION_SITE: usize = 54;
const AI_ROLE_SITE: usize = 25;
const DIRTY_LOG_LEN: usize = 2048;
const fn is_hq_site(site: usize) -> bool {
    matches!(site, 43..=54)
}
static WATCHES: Watches = Watches::new();
static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: [AtomicUsize; SITES] = [const { AtomicUsize::new(0) }; SITES];
static READS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static HOUR: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

static TEMPLATES: AtomicUsize = AtomicUsize::new(0);
static COUNTRIES: AtomicUsize = AtomicUsize::new(0);
static HQ_GROUPS: AtomicUsize = AtomicUsize::new(0);

struct DirtySlot {
    seq: AtomicU64,
    receiver: AtomicUsize,
}

impl DirtySlot {
    const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            receiver: AtomicUsize::new(0),
        }
    }
}

pub struct Watches {
    registry: WatchRegistry,
    hq_registry: WatchRegistry,
    log_cursor: AtomicU64,
    dirty_log: [DirtySlot; DIRTY_LOG_LEN],
    calls: collector_timing::hook_timing::CallCounters<SITES>,
    unchanged_unit_type_writes: AtomicU64,
    unchanged_ai_role_rebuilds: AtomicU64,
}

impl Watches {
    pub const fn new() -> Self {
        Self {
            registry: WatchRegistry::new().with_synchronous(),
            hq_registry: WatchRegistry::new().with_synchronous(),
            log_cursor: AtomicU64::new(0),
            dirty_log: [const { DirtySlot::new() }; DIRTY_LOG_LEN],
            calls: collector_timing::hook_timing::CallCounters::new(),
            unchanged_unit_type_writes: AtomicU64::new(0),
            unchanged_ai_role_rebuilds: AtomicU64::new(0),
        }
    }

    fn record_dirty(&self, receiver: usize) {
        let seq = self.log_cursor.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let slot = &self.dirty_log[(seq as usize) & (DIRTY_LOG_LEN - 1)];
        slot.seq.store(0, Ordering::Release);
        slot.receiver.store(receiver, Ordering::Relaxed);
        slot.seq.store(seq, Ordering::Release);
    }

    pub fn dirty_cursor(&self) -> u64 {
        self.log_cursor.load(Ordering::Acquire)
    }

    pub fn dirty_receivers_since(&self, since: u64, out: &mut Vec<usize>) -> Option<u64> {
        let now = self.log_cursor.load(Ordering::Acquire);
        if now < since || now - since > DIRTY_LOG_LEN as u64 {
            return None;
        }
        out.clear();
        let count = (now - since) as usize;
        if count > out.capacity()
            && engine_allocation::advisory(|| {
                engine_allocation::reserve(out, count - out.len())
            })
            .is_err()
        {
            return None;
        }
        for seq in (since + 1)..=now {
            let slot = &self.dirty_log[(seq as usize) & (DIRTY_LOG_LEN - 1)];
            if slot.seq.load(Ordering::Acquire) != seq {
                return None;
            }
            let receiver = slot.receiver.load(Ordering::Acquire);
            if slot.seq.load(Ordering::Acquire) != seq || receiver == 0 {
                return None;
            }
            out.push(receiver);
        }
        out.sort_unstable();
        out.dedup();
        (self.log_cursor.load(Ordering::Acquire) == now).then_some(now)
    }

    pub fn notify(&self, template: usize, site: usize) -> Notification<'_> {
        self.calls.increment(site);
        if is_hq_site(site) {
            self.hq_registry.notify(template)
        } else {
            self.notify_template(Some(template))
        }
    }

    fn notify_template(&self, receiver: Option<usize>) -> Notification<'_> {
        let guard = receiver.map_or_else(
            || self.registry.notify_every(),
            |receiver| self.registry.notify(receiver),
        );
        self.record_dirty(receiver.unwrap_or(0));
        guard
    }

    fn unit_type_notification(
        &self,
        memory: &impl Memory,
        data: usize,
        value: usize,
    ) -> Option<Notification<'_>> {
        self.calls.increment(UNIT_TYPE_SITE);
        let template = data.checked_sub(DATA).filter(|&pointer| pointer != 0);
        let unchanged = template.is_some()
            && data
                .checked_add(
                    engine_native::creferenced_division_template::UNIT_TYPE_OVERRIDE - DATA,
                )
                .and_then(|at| engine_native_memory::read::<u32>(memory, at))
                == Some(value as u32);
        if unchanged {
            self.unchanged_unit_type_writes
                .fetch_add(1, Ordering::Relaxed);
            None
        } else {
            Some(match template {
                Some(template) => {
                    let guard = self.registry.notify(template);
                    self.record_dirty(template);
                    guard
                }
                None => {
                    let guard = self.registry.notify_every();
                    self.record_dirty(0);
                    guard
                }
            })
        }
    }


}

pub trait Changes: Sync {
    fn fresh_only(&self) -> bool {
        false
    }
    fn quiet(&self) -> Option<(u64, u64)>;
    fn sequence(&self, template: usize) -> Option<(u64, u64)>;
    fn hq_sequence(&self, object: usize) -> Option<(u64, u64)> {
        self.sequence(object)
    }
    fn deployment_reset_sequence(&self, status: usize) -> Option<(u64, u64)> {
        self.sequence(status)
    }
    fn core_dependencies(&self) -> Option<(u64, u64)> {
        None
    }
    fn dirty_cursor(&self) -> Option<u64> {
        None
    }
    fn dirty_receivers_since(&self, _since: u64, _out: &mut Vec<usize>) -> Option<u64> {
        None
    }
}

impl Changes for Watches {
    fn quiet(&self) -> Option<(u64, u64)> {
        self.registry.quiet()
    }
    fn sequence(&self, template: usize) -> Option<(u64, u64)> {
        self.registry.sequence(template)
    }
    fn hq_sequence(&self, object: usize) -> Option<(u64, u64)> {
        self.hq_registry.sequence(object)
    }
    fn dirty_cursor(&self) -> Option<u64> {
        Some(Watches::dirty_cursor(self))
    }
    fn dirty_receivers_since(&self, since: u64, out: &mut Vec<usize>) -> Option<u64> {
        Watches::dirty_receivers_since(self, since, out)
    }
}

pub struct Observer;
impl Changes for Observer {
    fn fresh_only(&self) -> bool {
        collector_hook_failures::failed(collector_hook_failures::Family::Templates)
            && collector_hook_failures::fatal_installation_error().is_none()
    }
    fn quiet(&self) -> Option<(u64, u64)> {
        (!collector_hook_failures::failed(collector_hook_failures::Family::Templates))
            .then(|| WATCHES.quiet())
            .flatten()
    }
    fn sequence(&self, template: usize) -> Option<(u64, u64)> {
        (!collector_hook_failures::failed(collector_hook_failures::Family::Templates))
            .then(|| WATCHES.sequence(template))
            .flatten()
    }
    fn hq_sequence(&self, object: usize) -> Option<(u64, u64)> {
        (!collector_hook_failures::failed(collector_hook_failures::Family::Templates))
            .then(|| WATCHES.hq_sequence(object))
            .flatten()
    }
    fn deployment_reset_sequence(&self, status: usize) -> Option<(u64, u64)> {
        collector_model_inputs::local_subunit_changes::Changes::sequence(
            &collector_model_inputs::local_subunit_changes::Observer,
            status,
        )
    }
    fn core_dependencies(&self) -> Option<(u64, u64)> {
        collector_model_inputs::local_subunit_changes::Changes::quiet(
            &collector_model_inputs::local_subunit_changes::Observer,
        )
    }
    fn dirty_cursor(&self) -> Option<u64> {
        (!collector_hook_failures::failed(collector_hook_failures::Family::Templates))
            .then(|| WATCHES.dirty_cursor())
    }
    fn dirty_receivers_since(&self, since: u64, out: &mut Vec<usize>) -> Option<u64> {
        (!collector_hook_failures::failed(collector_hook_failures::Family::Templates))
            .then(|| WATCHES.dirty_receivers_since(since, out))
            .flatten()
    }
}

pub fn active() -> usize {
    WATCHES
        .registry
        .active()
        .saturating_add(WATCHES.hq_registry.active())
}

pub fn boundary(invalidate: bool) {
    if invalidate {
        WATCHES.record_dirty(0);
    }
    WATCHES.registry.boundary(invalidate);
    WATCHES.hq_registry.boundary(invalidate);
}

fn offer(templates: usize, countries: usize, hq_groups: usize) {
    let template_receivers = templates.saturating_add(countries.saturating_mul(3));
    if template_receivers != 0 {
        WATCHES.registry.offer(template_receivers);
    }
    let hq_receivers = hq_groups.saturating_mul(2);
    if hq_receivers != 0 {
        WATCHES.hq_registry.offer(hq_receivers);
    }
}

pub(crate) fn prepare(templates: usize, countries: usize) {
    TEMPLATES.fetch_max(templates, Ordering::Relaxed);
    record_countries(countries);
    // SAFETY: Crate-internal sizing helper called from `division_templates::Capacities::presize`.
    unsafe { presize() };
}

pub(crate) fn prepare_hq_groups(groups: usize) {
    record_hq_groups(groups);
    // SAFETY: Crate-internal sizing helper called from `group_counters::Capacities::presize`.
    unsafe { presize() };
}

/// # Safety
/// Run only during attach or the active session's serial sizing pass (or an isolated test), while
/// template-change watches remain live and teardown is excluded.
pub unsafe fn presize() {
    offer(
        TEMPLATES.load(Ordering::Relaxed),
        COUNTRIES.load(Ordering::Relaxed),
        HQ_GROUPS.load(Ordering::Relaxed),
    );
}

pub(crate) fn record_countries(countries: usize) {
    COUNTRIES.fetch_max(countries, Ordering::Relaxed);
}
pub(crate) fn record_hq_groups(groups: usize) {
    HQ_GROUPS.fetch_max(groups, Ordering::Relaxed);
}

pub fn collect() {
    WATCHES.registry.collect();
    WATCHES.hq_registry.collect();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub carried: u64,
    pub read: u64,
    pub rereads: u64,
}

pub(crate) fn record(counts: &Counts, templates: Option<usize>) {
    for (target, value) in READS
        .iter()
        .zip([counts.carried, counts.read, counts.rereads])
    {
        target.fetch_add(value, Ordering::Relaxed);
    }
    for (target, value) in HOUR.iter().zip([counts.carried, counts.read]) {
        target.store(value, Ordering::Relaxed);
    }
    if let Some(templates) = templates {
        TEMPLATES.store(templates, Ordering::Relaxed);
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
        BASE.store(base, Ordering::Release);
        let mut located = [(0, [0; 16]); SITES];
        if cfg!(feature = "template_changes")
            && MUTATIONS.iter().zip(&mut located).all(|((site, _), slot)| {
                collector_hooks::located_hook(base, site.rva)
                    .map(|code| *slot = code)
                    .is_ok()
            })
        {
            let alternate = |index: usize| {
                engine_sites::code(base, MUTATIONS[index].0.rva)
                    .is_ok_and(|code| code.is_alternate())
            };
            let equipment_permission = if alternate(NEW_EQUIPMENT_PERMISSION_SITE) {
                toggle_new_equipment_permission as *const () as usize
            } else {
                set_new_equipment_permission as *const () as usize
            };
            let manpower_call = alternate(HQ_MANPOWER_SITE);
            let identity = engine_sites::located()
                .filter(|located| located.base() == base)
                .and_then(|located| located.identity());
            let hq_destruction = hq_destruction_callback(identity) as *const () as usize;
            let callbacks: [usize; SITES] = [
                assign_editable_template_data as *const () as usize,
                assign_template_data as *const () as usize,
                read_template_data as *const () as usize,
                destroy_template as *const () as usize,
                reset_template_data as *const () as usize,
                rebuild_template_caches as *const () as usize,
                set_foreign_equipment_permission as *const () as usize,
                equipment_permission,
                set_regiment_cell as *const () as usize,
                set_regiment_cell_and_rebuild as *const () as usize,
                set_template_country as *const () as usize,
                set_template_name_group as *const () as usize,
                set_support_cell as *const () as usize,
                set_support_cell_and_rebuild as *const () as usize,
                set_template_equipment_niche as *const () as usize,
                set_template_foreign_origin as *const () as usize,
                set_template_hq_kind as *const () as usize,
                set_template_obsolete as *const () as usize,
                set_template_model_entity as *const () as usize,
                set_template_model_category as *const () as usize,
                set_regimental_support_cell as *const () as usize,
                set_regimental_support_cell_and_rebuild as *const () as usize,
                set_template_priority as *const () as usize,
                set_template_unit_type as *const () as usize,
                toggle_template_variant as *const () as usize,
                rebuild_template_ai_role as *const () as usize,
                resize_template_grids as *const () as usize,
                refresh_template_name_group as *const () as usize,
                set_template_force_recruiting as *const () as usize,
                effect_template_lock as *const () as usize,
                effect_template_cap as *const () as usize,
                effect_clear_template_cap as *const () as usize,
                effect_remove_template as *const () as usize,
                effect_country_template_lock as *const () as usize,
                set_staff_template as *const () as usize,
                set_default_garrison_template as *const () as usize,
                set_group_garrison_template as *const () as usize,
                set_state_garrison_template as *const () as usize,
                reset_occupation_status as *const () as usize,
                insert_occupation_group as *const () as usize,
                destroy_occupation_group as *const () as usize,
                destroy_occupation_status as *const () as usize,
                allocate_hq_deployment_order as *const () as usize,
                set_hq_target as *const () as usize,
                begin_hq_deployment as *const () as usize,
                cancel_hq_deployment as *const () as usize,
                destroy_hq_group as *const () as usize,
                requisition_hq_from_army as *const () as usize,
                rebuild_hq_requirements as *const () as usize,
                distribute_hq_equipment as *const () as usize,
                add_hq_manpower as *const () as usize,
                accept_hq_manpower as *const () as usize,
                take_hq_equipment as *const () as usize,
                refund_hq_equipment as *const () as usize,
                hq_destruction,
                set_garrison_priority as *const () as usize,
                update_template_tracked_variant as *const () as usize,
                set_template_symbol as *const () as usize,
                add_template_effect as *const () as usize,
                add_colonial_template_effect as *const () as usize,
            ];
            for (index, &(at, original)) in located.iter().enumerate() {
                let (hook, target) = if index == HQ_MANPOWER_SITE && manpower_call {
                    let displacement = i32::from_le_bytes(original[1..5].try_into().unwrap());
                    let target = at
                        .checked_add(5)
                        .and_then(|return_pc| return_pc.checked_add_signed(displacement as isize))
                        .ok_or("HQ manpower call target overflows")?;
                    let hook = unsafe { Hook::new_call(at, callbacks[index], original) }
                        .map_err(|_| "HQ manpower call hook construction failed")?;
                    (hook, target)
                } else {
                    let hook = unsafe { Hook::new(at, callbacks[index], original) }
                        .map_err(|_| "native hook construction failed")?;
                    let target = hook.trampoline();
                    (hook, target)
                };
                ORIGINAL[index].store(target, Ordering::Release);
                hooks.push(hook);
            }
        }
        Ok(Self { hooks })
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        if !enabled {
            WATCHES.record_dirty(0);
            WATCHES.registry.set_enabled(false);
            WATCHES.hq_registry.set_enabled(false);
            collector_observers::occupation_changes::forwarder(
                collector_observers::occupation_changes::Forwarder::Templates,
                false,
            );
            collector_observers::orders_group_changes::forwarder(false);
        }
        if !Hook::set_family_enabled_shared(&mut self.hooks, enabled)
            .map_err(|_| "native hook state change failed")?
        {
            return Ok(false);
        }
        WATCHES
            .registry
            .set_enabled(enabled && !self.hooks.is_empty());
        WATCHES
            .hq_registry
            .set_enabled(enabled && !self.hooks.is_empty());
        collector_observers::occupation_changes::forwarder(
            collector_observers::occupation_changes::Forwarder::Templates,
            enabled && !self.hooks.is_empty(),
        );
        collector_observers::orders_group_changes::forwarder(enabled && !self.hooks.is_empty());
        Ok(true)
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.hooks.iter().flat_map(Hook::executable_ranges)
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        collector_observers::occupation_changes::forwarder(
            collector_observers::occupation_changes::Forwarder::Templates,
            false,
        );
        collector_observers::orders_group_changes::forwarder(false);
        // SAFETY: like each Hook's relay, the watch tables are dropped only
        // once the hooks were never enabled, or were removed and drained
        // after the last capture.
        unsafe {
            WATCHES.registry.release();
            WATCHES.hq_registry.release();
        }
    }
}

fn receiver(receiver: Receiver, first: usize) -> usize {
    match receiver {
        Receiver::Data => first.saturating_sub(DATA),
        Receiver::Template | Receiver::Object => first,
        Receiver::OccupationTable => {
            first.saturating_sub(engine_mutations::template_mutations::OCCUPATION_MEMBERSHIP)
        }
        Receiver::OccupationGroup
        | Receiver::ScopeCountry
        | Receiver::CommandCountry
        | Receiver::Every => 0,
    }
}

fn selected_receiver(
    memory: &impl Memory,
    base: usize,
    kind: Receiver,
    first: usize,
    second: usize,
) -> Option<usize> {
    match kind {
        Receiver::Every => None,
        Receiver::OccupationGroup => first
            .checked_add(engine_mutations::template_mutations::OCCUPATION_PARENT)
            .and_then(|at| engine_native_memory::read::<u64>(memory, at))
            .and_then(|at| usize::try_from(at).ok())
            .filter(|&at| at != 0),
        Receiver::ScopeCountry | Receiver::CommandCountry => (if kind == Receiver::CommandCountry {
            first.checked_add(engine_mutations::template_mutations::COMMAND_COUNTRY)
        } else {
            second.checked_add(engine_mutations::template_mutations::EFFECT_SCOPE_COUNTRY)
        })
        .and_then(|at| engine_native_memory::read::<u32>(memory, at))
        .and_then(|raw| engine_mutations::country_input_mutations::of_link(memory, base, raw))
        .map(|country| country as usize),
        _ => Some(receiver(kind, first)).filter(|&at| at != 0),
    }
}

pub fn native_notification(
    watches: &Watches,
    site: usize,
    first: usize,
    second: usize,
) -> (Notification<'_>, Option<Notification<'static>>) {
    // SAFETY: all reads are guarded on the native calling thread.
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    notification(
        watches,
        &memory,
        BASE.load(Ordering::Acquire),
        site,
        first,
        second,
    )
}

fn notification<'a>(
    watches: &'a Watches,
    memory: &impl Memory,
    base: usize,
    site: usize,
    first: usize,
    second: usize,
) -> (Notification<'a>, Option<Notification<'static>>) {
    let selected = selected_receiver(memory, base, MUTATIONS[site].1, first, second);
    let occupation = (38..=41)
        .contains(&site)
        .then(|| collector_observers::occupation_changes::holder_changed(selected));
    let template = match selected {
        Some(at) => watches.notify(at, site),
        None => {
            watches.calls.increment(site);
            if is_hq_site(site) {
                watches.hq_registry.notify_every()
            } else {
                watches.notify_template(None)
            }
        }
    };
    (template, occupation)
}

type NativeFunction = unsafe extern "system-unwind" fn(usize, usize, usize, usize) -> usize;

macro_rules! callback {
    ($name:ident, $site:expr) => {
        unsafe extern "system-unwind" fn $name(
            first: usize,
            second: usize,
            third: usize,
            fourth: usize,
        ) -> usize {
            let timing = collector_timing::hook_timing::enter(
                collector_timing::hook_timing::Family::TemplateChanges,
            );
            let notification =
                ManuallyDrop::new(native_notification(&WATCHES, $site, first, second));
            let original: NativeFunction =
                unsafe { std::mem::transmute(ORIGINAL[$site].load(Ordering::Acquire)) };
            let result = timing.original(|| unsafe { original(first, second, third, fourth) });
            drop(ManuallyDrop::into_inner(notification));
            result
        }
    };
}
callback!(assign_editable_template_data, 0);
callback!(assign_template_data, 1);
callback!(read_template_data, 2);
callback!(destroy_template, 3);
callback!(reset_template_data, 4);
callback!(rebuild_template_caches, 5);
callback!(set_foreign_equipment_permission, 6);
callback!(set_new_equipment_permission, NEW_EQUIPMENT_PERMISSION_SITE);

unsafe extern "system-unwind" fn toggle_new_equipment_permission(
    toggle: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    const TOGGLE_TEMPLATE_DATA: usize = 0x08;
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let data = toggle
        .checked_add(TOGGLE_TEMPLATE_DATA)
        .and_then(|at| read::<u64>(&memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .unwrap_or(0);
    let notification = ManuallyDrop::new(native_notification(
        &WATCHES,
        NEW_EQUIPMENT_PERMISSION_SITE,
        data,
        second,
    ));
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[NEW_EQUIPMENT_PERMISSION_SITE].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(toggle, second, third, fourth) });
    drop(ManuallyDrop::into_inner(notification));
    result
}
callback!(set_regiment_cell, 8);
callback!(set_regiment_cell_and_rebuild, 9);
callback!(set_template_country, 10);
callback!(set_template_name_group, 11);
callback!(set_support_cell, 12);
callback!(set_support_cell_and_rebuild, 13);
callback!(set_template_equipment_niche, 14);
callback!(set_template_foreign_origin, 15);
callback!(set_template_hq_kind, 16);
callback!(set_template_obsolete, 17);
callback!(set_template_model_entity, 18);
callback!(set_template_model_category, 19);
callback!(set_regimental_support_cell, 20);
callback!(set_regimental_support_cell_and_rebuild, 21);
callback!(set_template_priority, 22);
unsafe extern "system-unwind" fn set_template_unit_type(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let running = ManuallyDrop::new(WATCHES.registry.running());
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let notification = ManuallyDrop::new(WATCHES.unit_type_notification(&memory, first, second));
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[UNIT_TYPE_SITE].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    drop(ManuallyDrop::into_inner(notification));
    drop(ManuallyDrop::into_inner(running));
    result
}
callback!(toggle_template_variant, 24);
callback!(update_template_tracked_variant, 56);
callback!(set_template_symbol, 57);
callback!(add_template_effect, 58);
callback!(add_colonial_template_effect, 59);
unsafe extern "system-unwind" fn rebuild_template_ai_role(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    use engine_native::creferenced_division_template::{AI_ROLE, AI_ROLE_FALLBACK};
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let running = ManuallyDrop::new(WATCHES.registry.running());
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let fields = first.checked_add(AI_ROLE - DATA);
    let read = || {
        fields
            .and_then(|at| engine_native_memory::read::<[u8; AI_ROLE_FALLBACK + 4 - AI_ROLE]>(&memory, at))
    };
    let before = read();
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[AI_ROLE_SITE].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    if before.is_some() && before == read() {
        WATCHES.calls.increment(AI_ROLE_SITE);
        WATCHES
            .unchanged_ai_role_rebuilds
            .fetch_add(1, Ordering::Relaxed);
    } else {
        drop(native_notification(&WATCHES, AI_ROLE_SITE, first, second));
    }
    drop(ManuallyDrop::into_inner(running));
    result
}
callback!(resize_template_grids, 26);
callback!(refresh_template_name_group, 27);
callback!(set_template_force_recruiting, 28);
callback!(effect_template_lock, 29);
callback!(effect_template_cap, 30);
callback!(effect_clear_template_cap, 31);
callback!(effect_remove_template, 32);
callback!(effect_country_template_lock, 33);
callback!(set_staff_template, 34);
callback!(set_default_garrison_template, 35);
callback!(set_group_garrison_template, 36);
callback!(set_state_garrison_template, 37);
callback!(reset_occupation_status, 38);
unsafe extern "system-unwind" fn insert_occupation_group(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
    fifth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let notification = ManuallyDrop::new(native_notification(&WATCHES, 39, first, second));
    let original: unsafe extern "system-unwind" fn(usize, usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIGINAL[39].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth, fifth) });
    drop(ManuallyDrop::into_inner(notification));
    result
}
callback!(destroy_occupation_group, 40);
callback!(destroy_occupation_status, 41);
callback!(allocate_hq_deployment_order, 42);
callback!(set_hq_target, 43);
callback!(begin_hq_deployment, 44);
callback!(cancel_hq_deployment, 45);
unsafe extern "system-unwind" fn destroy_hq_group(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let notification = ManuallyDrop::new((
        native_notification(&WATCHES, 46, first, second),
        collector_observers::orders_group_changes::forwarded(first),
        collector_observers::order_membership_changes::group_changing(first),
    ));
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[46].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    drop(ManuallyDrop::into_inner(notification));
    result
}
unsafe extern "system-unwind" fn requisition_hq_from_army(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let state = || {
        engine_native_memory::read::<u64>(
            &memory,
            first.wrapping_add(engine_native_land::template_hq_context::HOLDER),
        )
        .and_then(|holder| usize::try_from(holder).ok())
        .and_then(|holder| {
            if holder == 0 {
                Some((0, 0))
            } else {
                engine_native_memory::read::<u8>(
                    &memory,
                    holder.wrapping_add(engine_native_land::template_hq_context::REQUISITIONED),
                )
                .map(|flag| (holder, flag))
            }
        })
    };
    let running = ManuallyDrop::new(WATCHES.hq_registry.running());
    let before = state();
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[47].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    if before.is_none() || before != state() {
        drop(native_notification(&WATCHES, 47, first, second));
    }
    drop(ManuallyDrop::into_inner(running));
    result
}

unsafe extern "system-unwind" fn rebuild_hq_requirements(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let template = second.wrapping_sub(engine_native_land::template_hq_context::TEMPLATE_REQUIREMENTS);
    let running_templates = ManuallyDrop::new(WATCHES.registry.running());
    let running_hq = ManuallyDrop::new(WATCHES.hq_registry.running());
    let before = HqSource {
        source: second,
        requested: third as u32,
        template: running_templates.dependency_stamp(template),
        holder: running_hq.dependency_stamp(first),
    };
    let unchanged = HQ_SOURCES
        .try_lock()
        .ok()
        .and_then(|sources| {
            sources
                .binary_search_by_key(&first, |&(holder, _)| holder)
                .ok()
                .map(|at| sources[at].1)
        })
        .is_some_and(|held| same_hq_source(held, before));
    let notification = ManuallyDrop::new((!unchanged).then(|| WATCHES.notify(first, 48)));
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[48].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    drop(ManuallyDrop::into_inner(notification));
    let after_template = running_templates.dependency_stamp(template);
    let dirty = !unchanged || before.template.is_none() || before.template != after_template;
    if unchanged && dirty {
        drop(WATCHES.notify(first, 48));
    }
    let after_holder = running_hq.dependency_stamp(first);
    let expected_holder = before.holder.and_then(|(epoch, sequence)| {
        sequence
            .checked_add(u64::from(dirty))
            .map(|sequence| (epoch, sequence))
    });
    if before.template.is_some()
        && before.template == after_template
        && expected_holder.is_some()
        && expected_holder == after_holder
        && let Ok(mut sources) = HQ_SOURCES.try_lock()
        && let Ok(at) = sources.binary_search_by_key(&first, |&(holder, _)| holder)
    {
        sources[at].1 = HqSource {
            holder: after_holder,
            ..before
        };
    }
    drop(ManuallyDrop::into_inner(running_hq));
    drop(ManuallyDrop::into_inner(running_templates));
    result
}
fn equipment_delivered(available: i64, remaining: Option<i64>) -> bool {
    remaining.is_none_or(|remaining| remaining < available)
}

unsafe extern "system-unwind" fn distribute_hq_equipment(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let running = ManuallyDrop::new(WATCHES.hq_registry.running());
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[49].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    if equipment_delivered(fourth as i64, engine_native_memory::read::<i64>(&memory, second)) {
        drop(WATCHES.notify(first, 49));
    }
    drop(ManuallyDrop::into_inner(running));
    result
}

unsafe extern "system-unwind" fn add_hq_manpower(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let notification =
        ManuallyDrop::new(((second as i32) > 0).then(|| WATCHES.notify(first, HQ_MANPOWER_SITE)));
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[HQ_MANPOWER_SITE].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    drop(ManuallyDrop::into_inner(notification));
    result
}

unsafe extern "system-unwind" fn accept_hq_manpower(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = collector_timing::hook_timing::enter(
        collector_timing::hook_timing::Family::TemplateChanges,
    );
    let running = ManuallyDrop::new(WATCHES.hq_registry.running());
    let original: NativeFunction =
        unsafe { std::mem::transmute(ORIGINAL[51].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(first, second, third, fourth) });
    if (result as i32) > 0 {
        drop(WATCHES.notify(first, 51));
    }
    drop(ManuallyDrop::into_inner(running));
    result
}
callback!(take_hq_equipment, 52);
callback!(refund_hq_equipment, 53);
callback!(destroy_hq_deployment, HQ_DESTRUCTION_SITE);
callback!(set_garrison_priority, 55);

fn hq_destruction_callback(identity: Option<&[u8; 32]>) -> NativeFunction {
    match identity {
        Some(hash) if *hash == BUILD_1_20_1.exe_sha256 => destroy_hq_deployment_and_refresh_country,
        Some(hash) if [BUILD_1_19_5.exe_sha256, BUILD_1_19_4_2.exe_sha256].contains(hash) => {
            destroy_hq_deployment
        }
        _ => destroy_hq_deployment_and_refresh_all_countries,
    }
}

unsafe extern "system-unwind" fn destroy_hq_deployment_and_refresh_all_countries(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let countries = ManuallyDrop::new(WATCHES.notify_template(None));
    let result = unsafe { destroy_hq_deployment(first, second, third, fourth) };
    drop(ManuallyDrop::into_inner(countries));
    result
}

unsafe extern "system-unwind" fn destroy_hq_deployment_and_refresh_country(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let owner = first
        .checked_add(engine_native_land::template_hq_context::OWNER)
        .and_then(|at| read::<i32>(&memory, at));
    let country = ManuallyDrop::new(owner.is_none_or(|owner| owner > 0).then(|| {
        let base = BASE.load(Ordering::Acquire);
        let receiver = owner
            .and_then(|owner| {
                engine_mutations::country_input_mutations::of_link(&memory, base, owner as u32)
            })
            .map(|country| country as usize);
        WATCHES.notify_template(receiver)
    }));
    let result = unsafe { destroy_hq_deployment(first, second, third, fourth) };
    drop(ManuallyDrop::into_inner(country));
    result
}
