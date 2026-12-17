use super::*;
use super::{hook_failure, verify_hook};
use engine_decisions::decision_runtime as runtime;
use engine_events::script_event_sites::decisions as sites;
use replay_data::event_feed_rows::decisions::{self as rows, Operation};
use std::cell::Cell;
static ORIGINAL: [AtomicUsize; 27] = [const { AtomicUsize::new(0) }; 27];
static CALL: [AtomicUsize; 17] = [const { AtomicUsize::new(0) }; 17];
static TAP_CALLS: [AtomicU64; sites::TAPS.len()] = [const { AtomicU64::new(0) }; sites::TAPS.len()];
static HOURLY_CALLS: AtomicU64 = AtomicU64::new(0);
static CANDIDATE_FINALIZATION_CALLS: AtomicU64 = AtomicU64::new(0);
static CLEANUP_CALLS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(super) fn hook_calls() -> impl Iterator<Item = (engine_sites::Rva, &'static AtomicU64)> + Clone {
    sites::TAPS
        .into_iter()
        .zip(&TAP_CALLS)
        .filter(|(site, _)| site.rva != sites::CLEAR_CANDIDATES.rva)
        .map(|(site, count)| (site.rva, count))
        .chain([
            (sites::HOURLY_UPDATE.rva, &HOURLY_CALLS),
            (sites::CANDIDATE_FINALIZATION.rva, &CANDIDATE_FINALIZATION_CALLS),
            (sites::CLEAN_TARGETED.rva, &CLEANUP_CALLS[0]),
            (sites::CLEAN_TARGETED_TIMED.rva, &CLEANUP_CALLS[1]),
        ])
}
#[doc = " [`sites::ENTRIES`] from the first enclosing detour of a pre-store writer."]
const DETOURS: usize = 20;
#[doc = " [`sites::CALLS`] of the duration adds and the replaced-event retirement."]
const EXTEND_MISSION_TIMEOUT: usize = 14;
const EXTEND_DECISION_REMOVAL: usize = 15;
const REPLACE_EVENT_RETIREMENT: usize = 16;
std::thread_local! {static REENABLE:Cell<usize>=const {Cell::new(0)};static REACTIVATION:Cell<(usize,i32)>=const {Cell::new((0,0))};}
fn count(status: usize, container: u8) -> Result<u32, &'static str> {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let offset = *runtime::HEADERS
        .get(container as usize)
        .ok_or("decision pass container differs")?;
    let count = field::<i32>(&memory, status, offset + engine_native_memory::cpdx_array::COUNT)?;
    u32::try_from(count).map_err(|_| "decision pass count is negative")
}
fn begin(status: usize, container: u8) -> bool {
    match count(status, container) {
        Ok(0) => false,
        Ok(n) => {
            feed::decisions::marker(status, Operation::PassBegin, container, n, 0);
            true
        }
        Err(reason) => {
            feed::refuse(reason);
            false
        }
    }
}
fn end(status: usize, container: u8) {
    feed::decisions::marker(status, Operation::PassEnd, container, 0, 0);
}
fn close_reenable(status: usize) {
    if REENABLE.get() == status {
        end(status, rows::REENABLE);
        REENABLE.set(0);
    }
}
struct Anchor {
    guard: Option<feed::decisions::PassGuard>,
    completed: bool,
}
impl Drop for Anchor {
    fn drop(&mut self) {
        if !self.completed {
            if let Some(guard) = self.guard.take() {
                feed::decisions::pass_cancel_deferred(guard);
            }
            feed::refuse("decision pass did not return to close its anchor");
        }
    }
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn pass(status: usize, arg: usize, index: usize, container: u8) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let count_res = if container != rows::REMOVAL {
        count(status, container)
    } else if let (Some(active_addr), Some(count_addr)) = (
        status.checked_add(runtime::REMOVAL_PASS_ACTIVE),
        runtime::HEADERS
            .get(container as usize)
            .and_then(|offset| status.checked_add(offset + engine_native_memory::cpdx_array::COUNT)),
    ) {
        let mut active_byte = [0_u8; 1];
        let mut count_bytes = [0_u8; 4];
        if memory.copy_scattered(
            [active_addr, count_addr],
            &mut [&mut active_byte[..], &mut count_bytes[..]],
        ) == 2
        {
            if active_byte[0] != 0 {
                Ok(0)
            } else {
                u32::try_from(i32::from_le_bytes(count_bytes))
                    .map_err(|_| "decision pass count is negative")
            }
        } else {
            match field::<u8>(&memory, status, runtime::REMOVAL_PASS_ACTIVE) {
                Ok(0) => count(status, container),
                Ok(_) => Ok(0),
                Err(reason) => Err(reason),
            }
        }
    } else {
        match field::<u8>(&memory, status, runtime::REMOVAL_PASS_ACTIVE) {
            Ok(0) => count(status, container),
            Ok(_) => Ok(0),
            Err(reason) => Err(reason),
        }
    };
    type Original = unsafe extern "system-unwind" fn(usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[index].load(Ordering::Acquire)) };
    let n = match count_res {
        Ok(0) => return timing.original(|| unsafe { original(status, arg) }),
        Ok(n) => n,
        Err(reason) => {
            let mut flight = Flight::enter();
            feed::refuse(reason);
            let result = timing.original(|| unsafe { original(status, arg) });
            flight.returned();
            return result;
        }
    };
    let mut flight = Flight::enter();
    let pass_guard = feed::decisions::pass_begin_deferred(status, container, n);
    let mut anchor = Anchor {
        guard: Some(pass_guard),
        completed: false,
    };
    let result = timing.original(|| unsafe { original(status, arg) });
    if let Some(guard) = anchor.guard.take() {
        feed::decisions::pass_end_deferred(status, container, n, guard);
    }
    anchor.completed = true;
    flight.returned();
    result
}
macro_rules! pass_entry {
    ($name:ident,$index:expr,$container:expr) => {
        unsafe extern "system-unwind" fn $name(status: usize, arg: usize) -> usize {
            unsafe { pass(status, arg, $index, $container) }
        }
    };
}
pass_entry!(timed, 0, rows::TIMED);
pass_entry!(targeted, 1, rows::TARGETED);
pass_entry!(targeted_timed, 2, rows::TARGETED_TIMED);
pass_entry!(removal, 3, rows::REMOVAL);
unsafe extern "system-unwind" fn taken(status: usize, arg: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    type Original = unsafe extern "system-unwind" fn(usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[4].load(Ordering::Acquire)) };
    if REENABLE.get() != status {
        return timing.original(|| unsafe { original(status, arg) });
    }
    let mut flight = Flight::enter();
    close_reenable(status);
    let result = timing.original(|| unsafe { original(status, arg) });
    flight.returned();
    result
}
fn observe_erase_range(
    memory: &impl Memory,
    header: usize,
    first: usize,
    last: usize,
    mut retire: impl FnMut(usize, bool, bool),
) -> Result<(), &'static str> {
    let array = engine_native_memory::cpdx_array::Array::read(memory, header, 8)
        .ok_or("decision timer erase header unreadable")?;
    let first = u32::try_from(first).map_err(|_| "decision timer erase first differs")?;
    let last = u32::try_from(last).map_err(|_| "decision timer erase last differs")?;
    if first > last || last > array.count {
        return Err("decision timer erase range differs");
    }
    let status = REENABLE.get();
    let iteration = status != 0
        && status.checked_add(runtime::HEADERS[rows::REENABLE as usize]) == Some(header)
        && last == array.count
        && first.checked_add(1) == Some(last);
    for ordinal in first..last {
        let at = array
            .element(ordinal, 8)
            .ok_or("decision timer erase ordinal differs")?;
        let pointer = field::<u64>(memory, at, 0)? as usize;
        if pointer != 0 {
            retire(pointer, iteration, iteration);
        }
    }
    Ok(())
}
unsafe extern "system-unwind" fn erase_range(header: usize, first: usize, last: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    if let Err(reason) = observe_erase_range(&memory, header, first, last, feed::decisions::retire)
    {
        feed::refuse(reason);
    }
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[5].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(header, first, last) });
    flight.returned();
    result
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn reset_or_restore(status: usize, b: usize, c: usize, index: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    if index == 7 || b as u8 != 0 {
        feed::decisions::marker(status, Operation::Invalidate, 0, 0, 0);
    } else {
        clear_candidates(status);
    }
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[index].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(status, b, c) });
    flight.returned();
    result
}
unsafe extern "system-unwind" fn reset(a: usize, b: usize, c: usize) -> usize {
    unsafe { reset_or_restore(a, b, c, 6) }
}
unsafe extern "system-unwind" fn restore(a: usize, b: usize, c: usize) -> usize {
    unsafe { reset_or_restore(a, b, c, 7) }
}
unsafe extern "system-unwind" fn random(status: usize, definition: usize, target: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[8].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(status, definition, target) });
    feed::decisions::random(status, definition, target as u32);
    flight.returned();
    result
}
fn candidate_owner(memory: &impl Memory, header: usize) -> Result<(usize, u8), &'static str> {
    let base = BASE.load(Ordering::Acquire);
    for (kind, offset) in runtime::CANDIDATE_HEADERS.into_iter().enumerate() {
        if let Some(status) = header.checked_sub(offset)
            && engine_sites::at(base, engine_decisions::cdecision_status::VTABLE_RVA).is_some_and(
                |vtable| engine_native_memory::read::<u64>(memory, status) == Some(vtable as u64),
            )
        {
            return Ok((status, kind as u8));
        }
    }
    Err("decision candidate append owner differs")
}
fn appended_candidates(header: usize, before: Result<u32, &'static str>) {
    appended_candidates_for(header, before, None);
}
fn appended_candidates_for(
    header: usize,
    before: Result<u32, &'static str>,
    owner: Option<(usize, u8)>,
) {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let result = (|| {
        let before = before?;
        let array =
            engine_native_memory::cpdx_array::Array::read(&memory, header, runtime::CANDIDATE_STRIDE)
                .ok_or("decision candidate result header unreadable")?;
        if before > array.count {
            return Err("decision candidate append shrank its destination");
        }
        if before == array.count {
            return Ok(());
        }
        let (status, kind) = match owner {
            Some(known) => known,
            None => candidate_owner(&memory, header)?,
        };
        const BATCH: usize = 32;
        let mut raw = [0_u8; BATCH * runtime::CANDIDATE_STRIDE];
        let mut items = [(0_usize, 0_u32, 0_u32); BATCH];
        let mut first = before;
        while first < array.count {
            let count = ((array.count - first) as usize).min(BATCH);
            let span = array
                .slice(first, count as u32, runtime::CANDIDATE_STRIDE)
                .map_err(|_| "decision candidate result ordinal differs")?;
            if engine_native_memory::read_slice(&memory, span.data, &mut raw[..count * runtime::CANDIDATE_STRIDE]) {
                for (index, rec) in raw[..count * runtime::CANDIDATE_STRIDE]
                    .chunks_exact(runtime::CANDIDATE_STRIDE)
                    .enumerate()
                {
                    let target = u32::from_le_bytes(rec[0..4].try_into().unwrap());
                    let root = u32::from_le_bytes(
                        rec[runtime::CANDIDATE_ROOT..runtime::CANDIDATE_ROOT + 4]
                            .try_into()
                            .unwrap(),
                    );
                    let definition = u64::from_le_bytes(
                        rec[runtime::CANDIDATE_DEFINITION..runtime::CANDIDATE_DEFINITION + 8]
                            .try_into()
                            .unwrap(),
                    ) as usize;
                    items[index] = (definition, target, root);
                }
            } else {
                for index in 0..count {
                    let at = array
                        .element(first + index as u32, runtime::CANDIDATE_STRIDE)
                        .ok_or("decision candidate result ordinal differs")?;
                    let definition = field::<u64>(&memory, at, runtime::CANDIDATE_DEFINITION)? as usize;
                    let target = field::<u32>(&memory, at, 0)?;
                    let root = field::<u32>(&memory, at, runtime::CANDIDATE_ROOT)?;
                    items[index] = (definition, target, root);
                }
            }
            feed::decisions::candidates(status, kind, &items[..count]);
            first += count as u32;
        }
        Ok::<_, &'static str>(())
    })();
    if let Err(reason) = result {
        feed::refuse(reason);
    }
}
fn candidate_count(header: usize) -> Result<u32, &'static str> {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    engine_native_memory::cpdx_array::Array::read(&memory, header, runtime::CANDIDATE_STRIDE)
        .map(|a| a.count)
        .ok_or("decision candidate append header unreadable")
}
unsafe extern "system-unwind" fn country_candidate(
    header: usize,
    root: usize,
    definition: usize,
    target: usize,
) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let before = candidate_count(header);
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[9].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(header, root, definition, target) });
    appended_candidates(header, before);
    flight.returned();
    result
}
unsafe extern "system-unwind" fn state_candidates(
    status: usize,
    definition: usize,
    global: usize,
    explicit: usize,
) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let selected =
        field::<u8>(&memory, definition, runtime::EXPLICIT_TARGETS).map(|flag| flag != 0);
    let before = if selected == Ok(true) {
        Some(candidate_count(explicit))
    } else {
        None
    };
    if let Err(reason) = selected {
        feed::refuse(reason);
    }
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[10].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(status, definition, global, explicit) });
    if let Some(before) = before {
        appended_candidates(explicit, before);
    }
    flight.returned();
    result
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn global_candidates(closure: usize, arg: usize, index: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let destination = field::<u64>(&memory, closure, 0)
        .and_then(|inner| field::<u64>(&memory, inner as usize, 0))
        .map(|p| p as usize);
    let before = destination.and_then(candidate_count);
    type Original = unsafe extern "system-unwind" fn(usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[index].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(closure, arg) });
    match destination {
        Ok(header) => appended_candidates(header, before),
        Err(reason) => feed::refuse(reason),
    }
    flight.returned();
    result
}
macro_rules! global_entry {
    ($name:ident,$index:expr) => {
        unsafe extern "system-unwind" fn $name(a: usize, b: usize) -> usize {
            unsafe { global_candidates(a, b, $index) }
        }
    };
}
global_entry!(global_states, 11);
global_entry!(owned_states, 12);
global_entry!(controlled_states, 13);
global_entry!(related_states, 14);
fn filter_headers(
    memory: &impl Memory,
    headers: [usize; 2],
) -> Option<[engine_native_memory::cpdx_array::Array; 2]> {
    let mut raw0 = [0_u8; 16];
    let mut raw1 = [0_u8; 16];
    if memory.copy_scattered(headers, &mut [&mut raw0[..], &mut raw1[..]]) != 2 {
        return None;
    }
    let a0 = engine_native_memory::cpdx_array::Array::from_header(raw0, runtime::CANDIDATE_STRIDE)?;
    let a1 = engine_native_memory::cpdx_array::Array::from_header(raw1, runtime::CANDIDATE_STRIDE)?;
    Some([a0, a1])
}
unsafe extern "system-unwind" fn filter(status: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let headers = [
        status + runtime::CANDIDATE_HEADERS[2],
        status + runtime::CANDIDATE_HEADERS[3],
    ];
    let before = match filter_headers(&memory, headers) {
        Some([a0, a1]) => [Ok(a0.count), Ok(a1.count)],
        None => headers.map(candidate_count),
    };
    type Original = unsafe extern "system-unwind" fn(usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(ORIGINAL[15].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(status) });
    if let (Ok(b0), Ok(b1), Some([a0, a1])) = (before[0], before[1], filter_headers(&memory, headers))
    {
        if b0 != a0.count {
            appended_candidates_for(headers[0], Ok(b0), Some((status, 2)));
        }
        if b1 != a1.count {
            appended_candidates_for(headers[1], Ok(b1), Some((status, 3)));
        }
    } else {
        for ((header, kind), before) in headers.into_iter().zip([2u8, 3u8]).zip(before) {
            appended_candidates_for(header, before, Some((status, kind)));
        }
    }
    flight.returned();
    result
}
fn clear_candidates(status: usize) {
    feed::decisions::marker(
        status,
        Operation::Candidate,
        0,
        0,
        rows::ALL | rows::CLEAR_ALL_CANDIDATES,
    );
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn ignore_token(container: usize, token: usize, index: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let before = field::<u32>(&memory, container, 0x14);
    type Original = unsafe extern "system-unwind" fn(usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[index].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(container, token) });
    let after = field::<u32>(&memory, container, 0x14);
    if before == after && before.is_ok() {
        flight.returned();
        return result;
    }
    match container.checked_sub(runtime::IGNORED_TOKENS - 8) {
        Some(country) => feed::decisions::ignored(country, token, index == 16),
        None => feed::refuse("decision ignored-token owner underflow"),
    };
    flight.returned();
    result
}
unsafe extern "system-unwind" fn ignore(a: usize, b: usize) -> usize {
    unsafe { ignore_token(a, b, 16) }
}
unsafe extern "system-unwind" fn unignore(a: usize, b: usize) -> usize {
    unsafe { ignore_token(a, b, 17) }
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn update(status: usize, b: usize, index: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let previous = REENABLE.get();
    type Original = unsafe extern "system-unwind" fn(usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[index].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(status, b) });
    close_reenable(status);
    REENABLE.set(previous);
    flight.returned();
    result
}
unsafe extern "system-unwind" fn hourly(a: usize, b: usize) -> usize {
    HOURLY_CALLS.fetch_add(1, Ordering::Relaxed);
    unsafe { update(a, b, 18) }
}

unsafe extern "system-unwind" fn refresh(a: usize, b: usize) -> usize {
    unsafe { update(a, b, 19) }
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn detour(a: usize, b: usize, c: usize, index: usize) -> usize {
    use super::staging::{Detour, Unit, Witness};
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let unit = match index - DETOURS {
        0 => Unit::AutoActivation,
        1 => Unit::ScriptedActivation,
        2 => Unit::TimedSelection,
        3 => Unit::TargetedIgnore,
        4 => Unit::IgnoreAll,
        5 => Unit::RemovalRequest,
        _ => Unit::CandidateFinalization,
    };
    let detour = Detour::enter(unit);
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[index].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(a, b, c) });
    if unit == Unit::CandidateFinalization {
        feed::decisions::finalize_candidates(a);
    }
    detour.publish(|witness| match witness {
        Witness::Reactivated {
            status,
            definition,
            instance,
        } => super::reactivated(status, definition, instance),
        Witness::Selected { instance } => selected_result(instance, false),
        Witness::Ignored { instance, was } => committed_ignore(instance, was),
        Witness::RemovalRequested { instance, was } => committed_removal(instance, was),
        Witness::FiredMatch { .. } => feed::refuse(super::staging::OTHER_FRAME),
    });
    result
}
macro_rules! detour_entry {
    ($name:ident, $index:expr) => {
        unsafe extern "system-unwind" fn $name(a: usize, b: usize, c: usize) -> usize {
            unsafe { detour(a, b, c, $index) }
        }
    };
}
detour_entry!(auto_activation, DETOURS);
detour_entry!(scripted_activation, DETOURS + 1);
detour_entry!(timed_selection, DETOURS + 2);
detour_entry!(targeted_ignore_command, DETOURS + 3);
detour_entry!(ignore_all_command, DETOURS + 4);
detour_entry!(removal_request, DETOURS + 5);
unsafe extern "system-unwind" fn candidate_finalization(a: usize, b: usize, c: usize) -> usize {
    CANDIDATE_FINALIZATION_CALLS.fetch_add(1, Ordering::Relaxed);
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(ORIGINAL[DETOURS + 6].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(a, b, c) });
    feed::decisions::finalize_candidates(a);
    flight.returned();
    result
}
pub(super) fn selected_result(instance: usize, targeted: bool) {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let at = if targeted {
        engine_decisions::ctargeted_decision::DAYS
    } else {
        engine_decisions::ctimed_decision::DAYS
    };
    let result = field::<i32>(&memory, instance, at).and_then(|days| {
        emit_selected(
            instance,
            targeted,
            EventFeedSource::DecisionDurationChanged,
            Some(1),
            Some(days),
        )
    });
    if let Err(reason) = result {
        feed::refuse(reason);
    }
}
fn committed_ignore(instance: usize, was: bool) {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    match field::<u8>(
        &memory,
        instance,
        engine_decisions::ctargeted_decision::IGNORE,
    ) {
        Ok(now) => {
            feed::decisions::flags_committed(instance, Some((was, now != 0)), None)
        }
        Err(reason) => feed::refuse(reason),
    }
}
fn committed_removal(instance: usize, was: bool) {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let stored = field::<u8>(&memory, instance, runtime::REMOVE_REQUESTED);
    match stored {
        Ok(1) => feed::decisions::flags_committed(instance, None, Some(was)),
        Ok(_) => {}
        Err(reason) => feed::refuse(reason),
    }
}
/// # Safety
/// Only the replaced-event retirement call's detour calls this, on the native thread running it,
/// with that call's arguments.
unsafe fn retirement(a: usize, b: usize, c: usize) -> usize {
    use super::staging::{Detour, Unit, Witness};
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let detour = Detour::enter(Unit::FiredRetirement);
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original =
        unsafe { std::mem::transmute(CALL[REPLACE_EVENT_RETIREMENT].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(a, b, c) });
    detour.publish(|witness| match witness {
        Witness::FiredMatch { state, definition } => super::retired_fired(state, definition),
        _ => feed::refuse(super::staging::OTHER_FRAME),
    });
    result
}
/// # Safety
/// The arguments are ones the selected site's published original accepts with its ABI, and
/// every object they reach stays valid for the reads its site makes; one the original destroys
/// is an identity only once it returns.
unsafe fn call(a: usize, b: usize, c: usize, index: usize) -> usize {
    if index == REPLACE_EVENT_RETIREMENT {
        return unsafe { retirement(a, b, c) };
    }
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    let mut flight = Flight::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let selected = if index <= 6 {
        field::<u64>(&memory, b, 0).map(|p| p as usize)
    } else {
        Ok(a)
    };
    type Original = unsafe extern "system-unwind" fn(usize, usize, usize) -> usize;
    let original: Original = unsafe { std::mem::transmute(CALL[index].load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(a, b, c) });
    let observation = (|| {
        match index {
            0..=4 => {
                let container = if index == 0 {
                    rows::TAKEN
                } else if index == 1 {
                    rows::REMOVAL
                } else {
                    rows::REENABLE
                };
                let status = a
                    .checked_sub(runtime::HEADERS[container as usize])
                    .ok_or("decision append status underflow")?;
                feed::decisions::instance(
                    status,
                    selected?,
                    container,
                    Operation::Store,
                    if index == 4 { rows::ITERATION } else { 0 },
                );
            }
            5 | 6 => {
                if result != 0 {
                    feed::decisions::retire(selected?, false, false);
                }
            }
            7 => {
                REACTIVATION.set((a, b as i32));
            }
            8 => {
                feed::decisions::reactivated(a, b as i32, REACTIVATION.replace((0, 0)));
            }
            9 | 10 => {
                feed::decisions::write(a, None, Some(b as i32));
            }
            11 => {
                if result as u8 != 0 {
                    let was =
                        field::<u8>(&memory, b, engine_decisions::ctargeted_decision::IGNORE)?;
                    super::staging::stage(
                        super::staging::Unit::IgnoreAll,
                        super::staging::Witness::Ignored {
                            instance: b,
                            was: was != 0,
                        },
                    );
                }
            }
            12 | 13 => {
                if result != 0 {
                    let was = field::<u8>(&memory, result, runtime::REMOVE_REQUESTED)?;
                    super::staging::stage(
                        super::staging::Unit::RemovalRequest,
                        super::staging::Witness::RemovalRequested {
                            instance: result,
                            was: was == 1,
                        },
                    );
                }
            }
            EXTEND_MISSION_TIMEOUT | EXTEND_DECISION_REMOVAL => {
                super::lifecycle::adjustments::extended(a, c, index == EXTEND_DECISION_REMOVAL);
            }
            _ => return Err("decision selected call identity differs"),
        }
        Ok::<_, &'static str>(())
    })();
    if let Err(reason) = observation {
        feed::refuse(reason);
    }
    flight.returned();
    result
}
macro_rules! call_entry {
    ($name:ident,$index:expr) => {
        unsafe extern "system-unwind" fn $name(a: usize, b: usize, c: usize) -> usize {
            unsafe { call(a, b, c, $index) }
        }
    };
}
call_entry!(append_taken, 0);
call_entry!(append_removal, 1);
call_entry!(transfer, 2);
call_entry!(append_reenable, 3);
call_entry!(expiry_transfer, 4);
unsafe extern "system-unwind" fn clean_targeted(a: usize, b: usize, c: usize) -> usize {
    CLEANUP_CALLS[0].fetch_add(1, Ordering::Relaxed);
    unsafe { call(a, b, c, 5) }
}
unsafe extern "system-unwind" fn clean_targeted_timed(a: usize, b: usize, c: usize) -> usize {
    CLEANUP_CALLS[1].fetch_add(1, Ordering::Relaxed);
    unsafe { call(a, b, c, 6) }
}
call_entry!(reactivate_days, 7);
call_entry!(reactivate_state, 8);
call_entry!(console_days, 9);
call_entry!(console_all_days, 10);
call_entry!(ignore_selected, 11);
call_entry!(request_timed, 12);
call_entry!(request_targeted, 13);
call_entry!(extend_mission_timeout, EXTEND_MISSION_TIMEOUT);
call_entry!(extend_decision_removal, EXTEND_DECISION_REMOVAL);
call_entry!(replace_event_retirement, REPLACE_EVENT_RETIREMENT);
core::arch::global_asm!(
    ".text",
    ".globl event_feed_extend_mission_timeout",
    "event_feed_extend_mission_timeout:",
    "mov r8, r15",
    "jmp {timeout}",
    ".globl event_feed_extend_decision_removal",
    "event_feed_extend_decision_removal:",
    "mov r8, rsi",
    "jmp {removal}",
    timeout = sym extend_mission_timeout,
    removal = sym extend_decision_removal,
);
unsafe extern "system-unwind" {
    fn event_feed_extend_mission_timeout();
    fn event_feed_extend_decision_removal();
}
fn emit_selected(
    pointer: usize,
    _targeted: bool,
    source: EventFeedSource,
    state: Option<i32>,
    days: Option<i32>,
) -> Result<(), &'static str> {
    if !feed::decisions::write_result(pointer, state, days, source) {
        return Err("decision result has no owner baseline/pointer certificate");
    }
    Ok(())
}
unsafe extern "system-unwind" fn tap(r: &Registers, index: usize) {
    observe_tap(r, index, r.rdi);
}

unsafe extern "system-unwind" fn tap_timed_selection_postern(r: &Registers, index: usize) {
    observe_tap(r, index, r.rbx);
}

fn observe_tap(r: &Registers, index: usize, timed_selection: usize) {
    TAP_CALLS[index].fetch_add(1, Ordering::Relaxed);
    let _timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeedProvenance);
    match index {
        0 | 1 => {
            let status = if index == 0 { r.rbp } else { r.r14 };
            if REENABLE.get() != 0 {
                feed::refuse("decision re-enable anchor overlapped");
            }
            if begin(status, rows::REENABLE) {
                REENABLE.set(status);
            }
        }
        2..=10 => feed::decisions::cut(r.rbx),
        11 => feed::decisions::retire(r.rbx, true, true),
        12 => feed::decisions::retire(r.r14, true, false),
        13 => {
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            match field::<u64>(&memory, r.r14, 0) {
                Ok(pointer) => feed::decisions::cut(pointer as usize),
                Err(reason) => feed::refuse(reason),
            }
            if r.rax as i32 > 0 {
                feed::decisions::taken_erase(r.rdi, r.rbx, None, true);
            }
        }
        14 => feed::decisions::retire(r.r8, true, true),
        15 => super::staging::stage(
            super::staging::Unit::TimedSelection,
            super::staging::Witness::Selected { instance: timed_selection },
        ),
        16 => super::staging::stage(
            super::staging::Unit::TargetedSelection,
            super::staging::Witness::Selected { instance: r.rsi },
        ),
        17 => {
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            match field::<u8>(&memory, r.rcx, engine_decisions::ctargeted_decision::IGNORE) {
                Ok(was) => super::staging::stage(
                    super::staging::Unit::TargetedIgnore,
                    super::staging::Witness::Ignored {
                        instance: r.rcx,
                        was: was != 0,
                    },
                ),
                Err(reason) => feed::refuse(reason),
            }
        }
        19 => {
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            match field::<u64>(&memory, r.r8, 0) {
                Ok(pointer) if pointer != 0 => {
                    feed::decisions::retire(pointer as usize, true, false)
                }
                Ok(_) => {}
                Err(reason) => feed::refuse(reason),
            }
        }
        _ => feed::refuse("decision retained-state tap identity differs"),
    }
}
/// # Safety
/// `base` identifies the authenticated executable in this process. The caller owns these sites
/// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
pub(super) unsafe fn hooks(base: usize) -> Result<(Vec<Hook>, Vec<Tap>), String> {
    let verify = |site: native::Site| verify_hook::<16>(base, site);
    let callbacks = [
        timed as *const () as usize,
        targeted as *const () as usize,
        targeted_timed as *const () as usize,
        removal as *const () as usize,
        taken as *const () as usize,
        erase_range as *const () as usize,
        reset as *const () as usize,
        restore as *const () as usize,
        random as *const () as usize,
        country_candidate as *const () as usize,
        state_candidates as *const () as usize,
        global_states as *const () as usize,
        owned_states as *const () as usize,
        controlled_states as *const () as usize,
        related_states as *const () as usize,
        filter as *const () as usize,
        ignore as *const () as usize,
        unignore as *const () as usize,
        hourly as *const () as usize,
        refresh as *const () as usize,
        auto_activation as *const () as usize,
        scripted_activation as *const () as usize,
        timed_selection as *const () as usize,
        targeted_ignore_command as *const () as usize,
        ignore_all_command as *const () as usize,
        removal_request as *const () as usize,
        candidate_finalization as *const () as usize,
    ];
    let mut hooks = Vec::new();
    let mut taps = Vec::new();
    for (index, (site, callback)) in sites::ENTRIES.into_iter().zip(callbacks).enumerate() {
        let (at, original) = verify(site)?;
        let hook = unsafe { Hook::new(at, callback, original) }
            .map_err(|cause| hook_failure(site, "construction", cause))?
            .named(site.label());
        ORIGINAL[index].store(hook.trampoline(), Ordering::Release);
        hooks.push(hook);
    }
    let callbacks = [
        append_taken as *const () as usize,
        append_removal as *const () as usize,
        transfer as *const () as usize,
        append_reenable as *const () as usize,
        expiry_transfer as *const () as usize,
        clean_targeted as *const () as usize,
        clean_targeted_timed as *const () as usize,
        reactivate_days as *const () as usize,
        reactivate_state as *const () as usize,
        console_days as *const () as usize,
        console_all_days as *const () as usize,
        ignore_selected as *const () as usize,
        request_timed as *const () as usize,
        request_targeted as *const () as usize,
        event_feed_extend_mission_timeout as *const () as usize,
        event_feed_extend_decision_removal as *const () as usize,
        replace_event_retirement as *const () as usize,
    ];
    for (index, (site, callback)) in sites::CALLS.into_iter().zip(callbacks).enumerate() {
        let (at, original, len) = verify_call(base, site)?;
        let offset = i32::from_le_bytes([original[1], original[2], original[3], original[4]]);
        let target = at
            .checked_add(5)
            .and_then(|p| p.checked_add_signed(offset as isize))
            .ok_or_else(|| hook_failure(site, "construction", "selected call target overflow"))?;
        let hook = unsafe { Hook::new_call_span(at, callback, original, len) }
            .map_err(|cause| hook_failure(site, "construction", cause))?
            .named(site.label());
        CALL[index].store(target, Ordering::Release);
        hooks.push(hook);
    }
    for (index, site) in sites::TAPS.into_iter().enumerate() {
        if site.rva == sites::TARGETED_SELECTION_RESULT.rva
            || site.rva == sites::CLEAR_CANDIDATES.rva
        {
            continue;
        }
        let code = engine_sites::code(base, site.rva)
            .map_err(|cause| hook_failure(site, "sentinel", cause))?;
        let original = super::hook_original::<16>(code, site)?;
        let observer = if site.rva == sites::TIMED_SELECTION_RESULT.rva && code.is_alternate() {
            tap_timed_selection_postern
        } else {
            tap
        };
        taps.push(
            unsafe { Tap::new(code.address, observer, index, original) }
                .map_err(|cause| hook_failure(site, "construction", cause))?
                .named(site.label()),
        );
    }
    Ok((hooks, taps))
}

#[doc = " Adjacent CALLs own only their bytes before the next one."]
pub(super) const REACTIVATE_DAYS_LEN: usize =
    sites::REACTIVATE_TARGETED_STATE.rva.0 - sites::REACTIVATE_TARGETED_DAYS.rva.0;
pub(super) const REQUEST_TIMED_LEN: usize =
    sites::REQUEST_TARGETED.rva.0 - sites::REQUEST_TARGETED_TIMED.rva.0;

#[doc = " A CALL site's address, its patch bytes and the span it owns."]
fn verify_call(base: usize, site: native::Site) -> Result<(usize, [u8; 16], usize), String> {
    Ok(if site.rva == sites::REACTIVATE_TARGETED_DAYS.rva {
        let (at, original) = verify_hook::<REACTIVATE_DAYS_LEN>(base, site)?;
        (at, original, REACTIVATE_DAYS_LEN)
    } else if site.rva == sites::REQUEST_TARGETED_TIMED.rva {
        let (at, original) = verify_hook::<REQUEST_TIMED_LEN>(base, site)?;
        (at, original, REQUEST_TIMED_LEN)
    } else {
        let (at, original) = verify_hook::<16>(base, site)?;
        (at, original, 16)
    })
}

/// # Safety
/// `base` identifies the authenticated executable in this process. The caller owns these sites
/// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
pub(super) unsafe fn selection_tap(base: usize) -> Result<Tap, String> {
    let site = sites::TARGETED_SELECTION_RESULT;
    let (at, original) = verify_hook::<16>(base, site)?;
    unsafe { Tap::new(at, tap, 16, original) }
        .map(|tap| tap.named(site.label()))
        .map_err(|cause| hook_failure(site, "construction", cause))
}
