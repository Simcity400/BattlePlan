use collector_hooks::hook::{Hook, Registers, Tap, TapSafety};
use collector_primitives::world_lifetime;
use collector_timing::hook_timing;
use engine_mutations::world_lifetime_sites as native;
use engine_native_memory::Memory;
use std::{
    ops::Range,
    sync::atomic::{AtomicUsize, Ordering},
};

pub static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static DELETE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static STATE_RELOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static STRAITS_RELOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system-unwind" fn observe(_: &Registers, _: usize) {
    let _timing = hook_timing::enter(hook_timing::Family::WorldLifetime);
    world_lifetime::invalidate();
}
extern "system" fn deleting() {
    let _timing = hook_timing::enter(hook_timing::Family::WorldLifetime);
    world_lifetime::invalidate();
}
unsafe extern "system" fn state_reload(editor: usize, b: usize, c: usize, d: usize) -> usize {
    unsafe { reload(&STATE_RELOAD_ORIGINAL, editor, b, c, d) }
}
unsafe extern "system" fn straits_reload(map: usize, b: usize, c: usize, d: usize) -> usize {
    unsafe { reload(&STRAITS_RELOAD_ORIGINAL, map, b, c, d) }
}
/// # Safety
/// The original passed here is a live function with the hooked function's ABI that accepts these
/// arguments, and every object they reach stays valid for the reads its site makes; one the
/// original destroys is an identity only once it returns.
unsafe fn reload(original: &AtomicUsize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let timing = hook_timing::enter(hook_timing::Family::WorldLifetime);
    ACTIVE.fetch_add(1, Ordering::SeqCst);
    world_lifetime::invalidate();
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(original.load(Ordering::Acquire)) };
    let result = timing.original(|| unsafe { original(a, b, c, d) });
    world_lifetime::invalidate();
    ACTIVE.fetch_sub(1, Ordering::SeqCst);
    result
}

core::arch::global_asm!(
    ".text", ".globl world_delete_entry", ".seh_proc world_delete_entry", "world_delete_entry:",
    "sub rsp, 0xc8", ".seh_stackalloc 0xc8", ".seh_endprologue",
    "mov [rsp+0x20], rax", "mov [rsp+0x28], rcx", "mov [rsp+0x30], rdx",
    "mov [rsp+0x38], r8", "mov [rsp+0x40], r9", "mov [rsp+0x48], r10", "mov [rsp+0x50], r11",
    "movdqu [rsp+0x60], xmm0", "movdqu [rsp+0x70], xmm1", "movdqu [rsp+0x80], xmm2",
    "movdqu [rsp+0x90], xmm3", "movdqu [rsp+0xa0], xmm4", "movdqu [rsp+0xb0], xmm5",
    "lock inc qword ptr [rip+{active}]", "call {observer}",
    "lock dec qword ptr [rip+{active}]",
    "movdqu xmm0, [rsp+0x60]", "movdqu xmm1, [rsp+0x70]", "movdqu xmm2, [rsp+0x80]",
    "movdqu xmm3, [rsp+0x90]", "movdqu xmm4, [rsp+0xa0]", "movdqu xmm5, [rsp+0xb0]",
    "mov rax, [rsp+0x20]", "mov rcx, [rsp+0x28]", "mov rdx, [rsp+0x30]",
    "mov r8, [rsp+0x38]", "mov r9, [rsp+0x40]", "mov r10, [rsp+0x48]", "mov r11, [rsp+0x50]",
    ".globl world_delete_epilogue", "world_delete_epilogue:",
    "add rsp, 0xc8", "jmp qword ptr [rip+{original}]", ".seh_endproc",
    ".globl world_delete_end", "world_delete_end:",
    active = sym ACTIVE, observer = sym deleting, original = sym DELETE_ORIGINAL,
);
unsafe extern "system" {
    fn world_delete_entry();
    fn world_delete_end();
}
#[cfg(test)]
unsafe extern "system" {
    fn world_delete_epilogue();
}

pub struct Hooks {
    taps: [Tap; 2],
    delete: Hook,
    state_reload: Hook,
    straits_reload: Hook,
}
impl Hooks {
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(
        _memory: &impl Memory,
        base: usize,
        generation: u64,
    ) -> Result<Self, &'static str> {
        if generation == u64::MAX {
            return Err("native world occurrence exhausted or concurrent invalidation");
        }
        world_lifetime::begin(generation);
        let locate = |site: &native::Site| {
            engine_sites::hook(base, site.rva)
                .and_then(|code| Ok((code.address, code.sentinel::<16>()?)))
        };
        let located = (|| {
            Ok::<_, &'static str>([
                locate(&native::RESET)?,
                locate(&native::CONSTRUCT)?,
                locate(&native::STATE_RELOAD)?,
                locate(&native::STRAITS_RELOAD)?,
                locate(&native::DELETE)?,
            ])
        })();
        let [reset, construct, state_site, straits_site, delete_site] = match located {
            Ok(located) => located,
            Err(cause) => {
                collector_hooks::hook::installation::refused(
                    collector_hooks::hook::installation::Kind::Sentinel,
                    None,
                    cause,
                );
                return Err(cause);
            }
        };
        let tap = |(site, sentinel): (usize, [u8; 16])| unsafe {
            Tap::new(site, observe, 0, sentinel)
                .map_err(|_| "native world lifetime tap construction failed")
        };
        let taps = [tap(reset)?, tap(construct)?];
        let delete = unsafe {
            Hook::new_with_safety(
                delete_site.0,
                world_delete_entry as *const () as usize,
                delete_site.1,
                TapSafety {
                    in_flight: &ACTIVE,
                    stub: delete_range(),
                },
            )
        }
        .map_err(|_| "native world deletion hook construction failed")?;
        DELETE_ORIGINAL.store(delete.trampoline(), Ordering::SeqCst);
        let state_reload = unsafe {
            Hook::new(
                state_site.0,
                state_reload as *const () as usize,
                state_site.1,
            )
        }
        .map_err(|_| "native state reload hook construction failed")?;
        STATE_RELOAD_ORIGINAL.store(state_reload.trampoline(), Ordering::SeqCst);
        let straits_reload = unsafe {
            Hook::new(
                straits_site.0,
                straits_reload as *const () as usize,
                straits_site.1,
            )
        }
        .map_err(|_| "native straits reload hook construction failed")?;
        STRAITS_RELOAD_ORIGINAL.store(straits_reload.trampoline(), Ordering::SeqCst);
        Ok(Self {
            taps,
            delete,
            state_reload,
            straits_reload,
        })
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        if !enabled {
            world_lifetime::disable();
        }
        let [reset, construct] = &mut self.taps;
        let ready = Hook::set_enabled_batch(
            &mut [
                reset.publication_hook(),
                construct.publication_hook(),
                &mut self.delete,
                &mut self.state_reload,
                &mut self.straits_reload,
            ],
            enabled,
        )
        .map_err(|_| "native world lifetime hook state change failed")?;
        if ready {
            world_lifetime::set_enabled(enabled);
        }
        Ok(ready)
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.taps
            .iter()
            .flat_map(Tap::executable_ranges)
            .chain(self.delete.executable_ranges())
            .chain(self.state_reload.executable_ranges())
            .chain(self.straits_reload.executable_ranges())
            .chain(std::iter::once(delete_range()))
    }
}
fn delete_range() -> Range<usize> {
    world_delete_entry as *const () as usize..world_delete_end as *const () as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        CONTEXT, RtlLookupFunctionEntry, RtlVirtualUnwind,
    };

    #[test]
    fn deletion_flights_balance_before_native_early_return_and_reentry() {
        struct Probe {
            native_entries: usize,
            native_flights: usize,
        }
        extern "system" fn native(probe: *mut Probe, reenter: usize) -> *mut Probe {
            let state = unsafe { &mut *probe };
            state.native_entries += 1;
            state.native_flights |= ACTIVE.load(Ordering::SeqCst);
            if reenter == 0 {
                return probe;
            }
            unsafe { invoke(probe, 0) }
        }
        unsafe fn invoke(probe: *mut Probe, reenter: usize) -> *mut Probe {
            let entry: unsafe extern "system" fn(*mut Probe, usize) -> *mut Probe =
                unsafe { std::mem::transmute(world_delete_entry as *const ()) };
            unsafe { entry(probe, reenter) }
        }
        struct Original(usize);
        impl Drop for Original {
            fn drop(&mut self) {
                DELETE_ORIGINAL.store(self.0, Ordering::SeqCst);
            }
        }
        let _guard = collector_hooks::hook::FAMILY_TEST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _original =
            Original(DELETE_ORIGINAL.swap(native as *const () as usize, Ordering::SeqCst));
        assert_eq!(ACTIVE.load(Ordering::SeqCst), 0);
        for reenter in [0, 1] {
            let mut probe = Probe {
                native_entries: 0,
                native_flights: 0,
            };
            let result = unsafe { invoke(&raw mut probe, reenter) };
            assert_eq!(result, &raw mut probe);
            assert_eq!(probe.native_entries, reenter + 1);
            assert_eq!(probe.native_flights, 0);
            assert_eq!(ACTIVE.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn deleting_stub_unwinds_to_the_original_caller_stack() {
        let entry = world_delete_entry as *const () as usize;
        assert_eq!(
            unsafe { std::slice::from_raw_parts(entry as *const u8, 7) },
            &[0x48, 0x81, 0xec, 0xc8, 0, 0, 0]
        );
        #[repr(C, align(16))]
        struct AlignedContext(CONTEXT);
        #[repr(align(16))]
        struct Stack([u64; 32]);
        let mut stack = Stack([0; 32]);
        stack.0[25] = 0x1234_5678;
        let epilogue = world_delete_epilogue as *const () as usize;
        for (pc, rsp) in [
            (entry, stack.0.as_ptr() as u64 + 200),
            (entry + 7, stack.0.as_ptr() as u64),
            (epilogue, stack.0.as_ptr() as u64),
            (epilogue + 7, stack.0.as_ptr() as u64 + 200),
        ] {
            let mut image_base = 0;
            let function =
                unsafe { RtlLookupFunctionEntry(pc as u64, &raw mut image_base, std::ptr::null_mut()) };
            assert!(!function.is_null());
            let mut context = AlignedContext(unsafe { std::mem::zeroed() });
            context.0.Rip = pc as u64;
            context.0.Rsp = rsp;
            context.0.Rbx = 7;
            context.0.Rdi = 8;
            let mut handler_data = std::ptr::null_mut();
            let mut establisher = 0;
            unsafe {
                RtlVirtualUnwind(
                    0,
                    image_base,
                    pc as u64,
                    function,
                    &raw mut context.0,
                    &raw mut handler_data,
                    &raw mut establisher,
                    std::ptr::null_mut(),
                );
            }
            assert_eq!(context.0.Rip, stack.0[25], "pc {pc:x}");
            assert_eq!(context.0.Rsp, stack.0.as_ptr() as u64 + 208, "pc {pc:x}");
            assert_eq!((context.0.Rbx, context.0.Rdi), (7, 8));
        }
    }
}
