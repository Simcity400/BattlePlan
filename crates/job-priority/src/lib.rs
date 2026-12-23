
pub mod accounting;

use std::{
    cell::{Cell, RefCell},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub type Context = &'static (dyn std::any::Any + Send + Sync);

pub fn context() -> Option<Context> {
    CONTEXT.get()
}

pub fn set_context(context: Option<Context>) {
    CONTEXT.set(context);
}

pub fn with_context<T>(context: Option<Context>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Context>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CONTEXT.set(self.0);
        }
    }
    let _restore = Restore(CONTEXT.replace(context));
    work()
}

pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let context = CONTEXT.get();
    move || with_context(context, work)
}

pub fn spawn<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::thread::JoinHandle<T> {
    std::thread::spawn(carry(work))
}

pub fn spawn_in<'scope, 'env, T: Send + 'scope>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    work: impl FnOnce() -> T + Send + 'scope,
) -> std::thread::ScopedJoinHandle<'scope, T> {
    scope.spawn(carry(work))
}

pub trait SpawnCarried {
    fn spawn_carried<T: Send + 'static>(
        self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> std::io::Result<std::thread::JoinHandle<T>>;

    fn spawn_scoped_carried<'scope, 'env, T: Send + 'scope>(
        self,
        scope: &'scope std::thread::Scope<'scope, 'env>,
        work: impl FnOnce() -> T + Send + 'scope,
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, T>>;
}

impl SpawnCarried for std::thread::Builder {
    fn spawn_carried<T: Send + 'static>(
        self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> std::io::Result<std::thread::JoinHandle<T>> {
        self.spawn(carry(work))
    }

    fn spawn_scoped_carried<'scope, 'env, T: Send + 'scope>(
        self,
        scope: &'scope std::thread::Scope<'scope, 'env>,
        work: impl FnOnce() -> T + Send + 'scope,
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, T>> {
        self.spawn_scoped(scope, carry(work))
    }
}

#[derive(Clone, Copy, Default)]
struct Carried(Option<Context>);

impl std::fmt::Debug for Carried {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(if self.0.is_some() { "Some(context)" } else { "None" })
    }
}

thread_local! {
    static CONTEXT: Cell<Option<Context>> = const { Cell::new(None) };
    static JOB: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    static BACKGROUND: Cell<bool> = const { Cell::new(false) };
    static BACKGROUND_CORE: Cell<Option<Processors>> = const { Cell::new(None) };
    static CONFINED: Cell<Option<Processors>> = const { Cell::new(None) };
    static LEVEL: Cell<Option<(Level, bool)>> = const { Cell::new(None) };
}

static BACKGROUND_CORE_TARGET: std::sync::OnceLock<Option<Processors>> =
    std::sync::OnceLock::new();

fn background_core_target() -> Option<Processors> {
    *BACKGROUND_CORE_TARGET.get_or_init(|| {
        if !Processors::one_group() {
            return None;
        }
        let process = Processors::process()?;
        let mut list: Vec<usize> = cores(process.group)
            .into_iter()
            .map(|core| core & process.mask)
            .filter(|core| *core != 0)
            .collect();
        if list.len() < 6 {
            return None;
        }
        list.sort_unstable();
        Some(Processors {
            mask: *list.last()?,
            group: process.group,
        })
    })
}

pub fn confine_background_core(confine: bool) {
    if confine {
        if BACKGROUND_CORE.get().is_some() {
            return;
        }
        let Some(target) = background_core_target() else {
            return;
        };
        let Some(previous) = Processors::current() else {
            return;
        };
        BACKGROUND_CORE.set(Some(previous));
        target.enter();
    } else if let Some(previous) = BACKGROUND_CORE.take() {
        previous.enter();
    }
}

pub fn follow() {
    let Some((level, lowered)) = LEVEL.get() else {
        return;
    };
    if lowered && !JobPriority::current().background() {
        set_thread_priority(level, false);
        LEVEL.set(Some((level, false)));
    }
}

pub fn confined<T>(work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Processors>, Option<Processors>, Caller);
    impl Drop for Restore {
        fn drop(&mut self) {
            CONFINED.set(self.0);
            if let Some(processors) = self.1 {
                processors.enter();
            }
            self.2.clone().enter();
        }
    }
    let all = Processors::current().filter(|_| Processors::one_group());
    let _restore = Restore(CONFINED.get(), all, Caller::current());
    set_thread_priority(Level::BelowNormal, false);
    if let Some(half) = all.and_then(Processors::half) {
        CONFINED.set(Some(half));
        half.enter();
    }
    work()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Processors {
    mask: usize,
    group: u16,
}

impl Processors {
    fn current() -> Option<Self> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::{
                SystemInformation::GROUP_AFFINITY,
                Threading::{GetCurrentThread, GetThreadGroupAffinity},
            };
            let mut affinity: GROUP_AFFINITY = std::mem::zeroed();
            (GetThreadGroupAffinity(GetCurrentThread(), &raw mut affinity) != 0).then_some(Self {
                mask: affinity.Mask,
                group: affinity.Group,
            })
        }
        #[cfg(target_os = "linux")]
        {
            linux::affinity(0).map(|mask| Self { mask, group: 0 })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        None
    }

    fn one_group() -> bool {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Threading::GetActiveProcessorGroupCount() == 1
        }
        #[cfg(target_os = "linux")]
        {
            linux::one_group()
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        false
    }

    fn process() -> Option<Self> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};
            let (mut process, mut system) = (0, 0);
            (GetProcessAffinityMask(GetCurrentProcess(), &raw mut process, &raw mut system) != 0)
                .then_some(Self {
                    mask: process,
                    group: 0,
                })
        }
        #[cfg(target_os = "linux")]
        {
            linux::affinity(std::process::id() as libc::pid_t).map(|mask| Self { mask, group: 0 })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        None
    }

    fn half(self) -> Option<Self> {
        let cores: Vec<usize> = cores(self.group)
            .into_iter()
            .map(|core| core & self.mask)
            .filter(|core| *core != 0)
            .collect();
        Some(Self {
            mask: upper_half(cores)?,
            ..self
        })
    }

    fn enter(self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::{
                SystemInformation::GROUP_AFFINITY,
                Threading::{GetCurrentThread, SetThreadGroupAffinity},
            };
            let affinity = GROUP_AFFINITY {
                Mask: self.mask,
                Group: self.group,
                Reserved: [0; 3],
            };
            SetThreadGroupAffinity(GetCurrentThread(), &raw const affinity, std::ptr::null_mut());
        }
        #[cfg(target_os = "linux")]
        linux::enter(self.mask);
    }

    fn confine(processors: Option<Self>) {
        match processors {
            Some(processors) => {
                CONFINED.set(Some(processors));
                processors.enter();
            }
            None => {
                if CONFINED.take().is_some()
                    && let Some(all) = Self::process()
                {
                    all.enter();
                }
            }
        }
    }
}

fn upper_half(mut cores: Vec<usize>) -> Option<usize> {
    if cores.len() < 2 {
        return None;
    }
    cores.sort_unstable();
    let kept = cores.len() / 2;
    Some(cores[cores.len() - kept..].iter().fold(0, |mask, core| mask | core))
}

fn cores(group: u16) -> Vec<usize> {
    #[cfg(windows)]
    unsafe {
        use std::mem::{offset_of, size_of};
        use windows_sys::Win32::System::SystemInformation::{
            GROUP_AFFINITY, GetLogicalProcessorInformationEx, LOGICAL_PROCESSOR_RELATIONSHIP,
            PROCESSOR_RELATIONSHIP, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
        };
        type Record = SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
        let mut length = 0;
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &raw mut length);
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        if GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr().cast(),
            &raw mut length,
        ) == 0
        {
            return Vec::new();
        }
        let bytes = std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length as usize);
        let field = |at: usize, offset: usize, size: usize| bytes.get(at + offset..)?.get(..size);
        let relationship = (
            offset_of!(Record, Relationship),
            size_of::<LOGICAL_PROCESSOR_RELATIONSHIP>(),
        );
        let processor = offset_of!(Record, Anonymous);
        let masks = processor + offset_of!(PROCESSOR_RELATIONSHIP, GroupMask);
        let mut cores = Vec::new();
        let mut at = 0;
        while let (Some(kind), Some(size)) = (
            field(at, relationship.0, relationship.1),
            field(at, offset_of!(Record, Size), size_of::<u32>()),
        ) {
            let kind = kind.as_ptr().cast::<LOGICAL_PROCESSOR_RELATIONSHIP>().read_unaligned();
            let size = size.as_ptr().cast::<u32>().read_unaligned() as usize;
            if size == 0 || at + size > bytes.len() {
                break;
            }
            let count = field(
                at,
                processor + offset_of!(PROCESSOR_RELATIONSHIP, GroupCount),
                size_of::<u16>(),
            )
            .map(|count| count.as_ptr().cast::<u16>().read_unaligned());
            if kind == RelationProcessorCore
                && let Some(count) = count
            {
                for index in 0..usize::from(count) {
                    let offset = masks + index * size_of::<GROUP_AFFINITY>();
                    if offset + size_of::<GROUP_AFFINITY>() > size {
                        break;
                    }
                    #[expect(clippy::cast_ptr_alignment, reason = "the pointer is only read through read_unaligned")]
                    let mask = bytes[at + offset..].as_ptr().cast::<GROUP_AFFINITY>();
                    let mask = mask.read_unaligned();
                    if mask.Group == group {
                        cores.push(mask.Mask);
                    }
                }
            }
            at += size;
        }
        cores
    }
    #[cfg(target_os = "linux")]
    {
        if group == 0 { linux::cores() } else { Vec::new() }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = group;
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
mod linux {
    const WORD: usize = usize::BITS as usize;

    pub(super) fn one_group() -> bool {
        std::fs::read_to_string("/sys/devices/system/cpu/possible")
            .ok()
            .and_then(|list| super::cpu_list(&list))
            .is_some()
    }

    pub(super) fn affinity(pid: libc::pid_t) -> Option<usize> {
        // SAFETY: an all-zero cpu_set_t is the empty set.
        let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        // SAFETY: set is writable with the size given.
        if unsafe { libc::sched_getaffinity(pid, size_of::<libc::cpu_set_t>(), &raw mut set) } != 0 {
            return None;
        }
        let mut mask = 0usize;
        for cpu in 0..libc::CPU_SETSIZE as usize {
            // SAFETY: cpu is below CPU_SETSIZE.
            if unsafe { libc::CPU_ISSET(cpu, &set) } {
                if cpu >= WORD {
                    return None;
                }
                mask |= 1 << cpu;
            }
        }
        (mask != 0).then_some(mask)
    }

    pub(super) fn enter(mask: usize) {
        // SAFETY: an all-zero cpu_set_t is the empty set.
        let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        for cpu in (0..WORD).filter(|cpu| mask & (1 << cpu) != 0) {
            // SAFETY: cpu is below usize::BITS, which is below CPU_SETSIZE.
            unsafe { libc::CPU_SET(cpu, &mut set) };
        }
        // SAFETY: set is a valid cpu_set_t of the size given; pid 0 is the calling thread.
        unsafe { libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &raw const set) };
    }

    pub(super) fn cores() -> Vec<usize> {
        let Ok(entries) = std::fs::read_dir("/sys/devices/system/cpu") else {
            return Vec::new();
        };
        let mut cores: Vec<usize> = entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_str().is_some_and(|name| name.strip_prefix("cpu").is_some_and(|n| n.parse::<usize>().is_ok())))
            .filter_map(|entry| {
                let topology = entry.path().join("topology");
                std::fs::read_to_string(topology.join("core_cpus_list"))
                    .or_else(|_| std::fs::read_to_string(topology.join("thread_siblings_list")))
                    .ok()
            })
            .filter_map(|list| super::cpu_list(&list))
            .collect();
        cores.sort_unstable();
        cores.dedup();
        cores
    }
}

#[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "only Linux reads CPU lists"))]
fn cpu_list(list: &str) -> Option<usize> {
    let mut mask = 0usize;
    for part in list.trim().split(',').filter(|part| !part.is_empty()) {
        let (first, last) = match part.split_once('-') {
            Some((first, last)) => (first.parse::<u32>().ok()?, last.parse::<u32>().ok()?),
            None => {
                let only = part.parse::<u32>().ok()?;
                (only, only)
            }
        };
        if first > last || last >= usize::BITS {
            return None;
        }
        for cpu in first..=last {
            mask |= 1 << cpu;
        }
    }
    (mask != 0).then_some(mask)
}

pub fn background_thread() {
    BACKGROUND.set(true);
    enter_background_mode();
}

pub fn foreground_thread() {
    let _ = worker(false);
}

static PACKING_FOREGROUND: AtomicBool = AtomicBool::new(false);
static PACKING_PROMOTED: AtomicBool = AtomicBool::new(false);

pub fn set_packing_foreground(foreground: bool) {
    PACKING_FOREGROUND.store(foreground, Ordering::Release);
}

pub fn is_packing_foreground() -> bool {
    PACKING_FOREGROUND.load(Ordering::Acquire)
}

pub fn set_packing_promoted(promoted: bool) {
    PACKING_PROMOTED.store(promoted, Ordering::Release);
}

pub fn is_packing_promoted() -> bool {
    PACKING_PROMOTED.load(Ordering::Acquire)
}

pub fn is_background_thread() -> bool {
    BACKGROUND.get()
}

pub fn as_caller<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let background = is_background_thread();
    move || {
        let _ = worker(background);
        work()
    }
}

pub fn below_normal<T>(work: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = worker(self.0);
        }
    }
    let _restore = Restore(is_background_thread());
    let _ = worker(true);
    work()
}

pub fn worker(background: bool) -> std::io::Result<()> {
    if BACKGROUND.get() == background {
        return Ok(());
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            THREAD_PRIORITY_NORMAL,
        };
        let priority = if background {
            THREAD_PRIORITY_BELOW_NORMAL
        } else {
            THREAD_PRIORITY_NORMAL
        };
        if SetThreadPriority(GetCurrentThread(), priority) == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    BACKGROUND.set(background);
    Ok(())
}

pub fn usable_processors() -> usize {
    if let Some(process) = Processors::process() {
        let count = process.mask.count_ones() as usize;
        if count > 0 {
            return count;
        }
    }
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

pub fn frame_thread() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

pub fn lowest_thread() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

fn enter_background_mode() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Normal,
    BelowNormal,
}

#[derive(Clone, Debug, Default)]
pub struct JobPriority(Option<Arc<AtomicBool>>, bool, Option<Processors>, Carried);

impl JobPriority {
    pub fn current() -> Self {
        JOB.with(|job| {
            Self(
                job.borrow().clone(),
                BACKGROUND.get(),
                CONFINED.get(),
                Carried(CONTEXT.get()),
            )
        })
    }

    pub fn run<T>(background: Arc<AtomicBool>, work: impl FnOnce() -> T) -> T {
        struct Restore(Option<Option<Arc<AtomicBool>>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                if let Some(previous) = self.0.take() {
                    JOB.with(|job| *job.borrow_mut() = previous);
                }
            }
        }
        let caller = Caller::current();
        struct Priority(Option<Caller>);
        impl Drop for Priority {
            fn drop(&mut self) {
                if let Some(caller) = self.0.take() {
                    caller.enter();
                }
            }
        }
        let _priority = Priority(Some(caller));
        let _restore = Restore(Some(JOB.with(|job| job.replace(Some(background)))));
        JobPriority::current().enter(Level::Normal);
        work()
    }

    pub fn background(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|background| background.load(Ordering::Acquire))
    }

    pub fn enter(self, level: Level) {
        let lowered = self.background();
        Processors::confine(self.2);
        CONTEXT.set(self.3.0);
        JOB.with(|job| *job.borrow_mut() = self.0);
        if self.1 {
            LEVEL.set(None);
            background_thread();
        } else {
            LEVEL.set(Some((level, lowered)));
            set_thread_priority(level, lowered);
        }
    }
}

static OUT_OF_THE_WAY: AtomicBool = AtomicBool::new(false);

pub fn stay_out_of_the_way() -> std::io::Result<()> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, IDLE_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
            ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
        };
        if SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let efficient = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const efficient).cast(), size_of_val(&efficient) as u32);
    }
    OUT_OF_THE_WAY.store(true, Ordering::Release);
    leave_the_disk();
    Ok(())
}

pub fn notice_at_once() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

fn leave_the_disk() {
    #[cfg(windows)]
    if OUT_OF_THE_WAY.load(Ordering::Acquire) {
        unsafe {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
            SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Caller {
    job: JobPriority,
    priority: i32,
    level: Option<(Level, bool)>,
}

impl Caller {
    pub fn current() -> Self {
        #[cfg(windows)]
        let priority = unsafe {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
            GetThreadPriority(GetCurrentThread())
        };
        #[cfg(not(windows))]
        let priority = 0;
        Self {
            job: JobPriority::current(),
            priority,
            level: LEVEL.get(),
        }
    }

    pub fn enter(self) {
        Processors::confine(self.job.2);
        CONTEXT.set(self.job.3.0);
        JOB.with(|job| *job.borrow_mut() = self.job.0);
        LEVEL.set(self.level);
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
            SetThreadPriority(GetCurrentThread(), self.priority);
        }
        leave_the_disk();
    }
}

fn set_thread_priority(level: Level, lowered: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL,
        };
        let priority = match (level, lowered) {
            (Level::Normal, false) => THREAD_PRIORITY_NORMAL,
            (Level::Normal, true) | (Level::BelowNormal, false) => THREAD_PRIORITY_BELOW_NORMAL,
            (Level::BelowNormal, true) => THREAD_PRIORITY_LOWEST,
        };
        SetThreadPriority(GetCurrentThread(), priority);
    }
    #[cfg(not(windows))]
    let _ = (level, lowered);
}
