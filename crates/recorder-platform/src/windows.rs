use crate::games::{GameProcess, Thread, classify};
use std::{
    ffi::{OsStr, OsString, c_void},
    io,
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr,
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::System::{
        SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessInformation},
        Threading::{NtQueryInformationProcess, ProcessBasicInformation},
    },
    Win32::{
        Foundation::*,
        System::{
            Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
            LibraryLoader::*,
            Memory::*,
            ProcessStatus::GetMappedFileNameW,
            Threading::*,
            Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
            WindowsProgramming::{SYSTEM_PROCESS_INFORMATION, SYSTEM_THREAD_INFORMATION},
        },
    },
};

pub struct Handle(pub HANDLE);
impl Handle {
    pub fn new(raw: HANDLE) -> Result<Self, String> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error().to_string())
        } else {
            Ok(Self(raw))
        }
    }
    pub fn signaled(&self) -> Result<bool, String> {
        self.wait(0)
    }
    pub fn wait(&self, milliseconds: u32) -> Result<bool, String> {
        match unsafe { WaitForSingleObject(self.0, milliseconds) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error().to_string()),
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

pub fn game_processes() -> Result<Vec<GameProcess>, String> {
    game_processes_named("hoi4.exe")
}

pub fn game_present(pid: u32, start_time: u64) -> Result<bool, String> {
    Ok(game_processes()?
        .iter()
        .any(|game| game.pid == pid && game.start_time == start_time))
}

pub(crate) fn game_processes_named(name: &str) -> Result<Vec<GameProcess>, String> {
    let mut found = Vec::new();
    if !runs_nowhere(name) {
        visit_named_processes(name, |game, _| found.push(game))?;
    }
    Ok(found)
}

const SYSTEM_BASIC_PROCESS_INFORMATION: SYSTEM_INFORMATION_CLASS = 252;

#[repr(C)]
struct BasicProcess {
    next: u32,
    _pid: HANDLE,
    _parent: HANDLE,
    _sequence: u64,
    image: UNICODE_STRING,
}

fn is_named(image: &UNICODE_STRING, name: &str) -> bool {
    !image.Buffer.is_null()
        && image.Buffer.is_aligned()
        // SAFETY: both callers pass a name NtQuerySystemInformation wrote: Buffer points at Length bytes of UTF-16 inside the listing they still hold.
        && OsString::from_wide(unsafe { std::slice::from_raw_parts(image.Buffer, usize::from(image.Length) / 2) })
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
}

fn runs_nowhere(name: &str) -> bool {
    let Ok(listing) = system_listing(SYSTEM_BASIC_PROCESS_INFORMATION) else { return false };
    let mut rest = listing.as_slice();
    while let Some(entry) = rest.get(..size_of::<BasicProcess>() / size_of::<u64>()) {
        // SAFETY: entry spans a whole BasicProcess inside the listing, is aligned as u64 (the structure's own alignment), and any bits are valid for its fields.
        let entry = unsafe { &*entry.as_ptr().cast::<BasicProcess>() };
        if is_named(&entry.image, name) {
            return false;
        }
        match entry.next as usize {
            0 => return true,
            next if next % size_of::<u64>() == 0 => rest = rest.get(next / size_of::<u64>()..).unwrap_or_default(),
            _ => return false,
        }
    }
    false
}

fn visit_named_processes(
    name: &str,
    mut on_match: impl FnMut(GameProcess, &[Thread]),
) -> Result<(), String> {
    let listing = system_listing(SystemProcessInformation)?;
    let bytes_len = listing.len() * size_of::<u64>();
    let base = listing.as_ptr().cast::<u8>();
    let mut offset = 0usize;
    loop {
        let Some(header_end) = offset.checked_add(size_of::<SYSTEM_PROCESS_INFORMATION>()) else {
            break;
        };
        if header_end > bytes_len {
            break;
        }
        // SAFETY: offset < header_end <= bytes_len, so base.add(offset) stays within listing.
        #[expect(clippy::cast_ptr_alignment, reason = "is_aligned is checked before the pointer is dereferenced")]
        let header_ptr = unsafe { base.add(offset) }.cast::<SYSTEM_PROCESS_INFORMATION>();
        if !header_ptr.is_aligned() {
            break;
        }
        // SAFETY: header_ptr is aligned and offset..header_end lies within the OS-owned listing.
        let entry = unsafe { &*header_ptr };
        let image = &entry.ImageName;
        if is_named(image, name) {
            let count = entry.NumberOfThreads as usize;
            let raw_threads = if count == 0 {
                &[]
            } else {
                let Some(threads_bytes) = count.checked_mul(size_of::<SYSTEM_THREAD_INFORMATION>())
                else {
                    break;
                };
                let Some(threads_end) = header_end.checked_add(threads_bytes) else {
                    break;
                };
                if threads_end > bytes_len {
                    break;
                }
                // SAFETY: header_end <= threads_end <= bytes_len, derived directly from base so
                // provenance spans the full listing buffer rather than narrowing through entry.
                #[expect(clippy::cast_ptr_alignment, reason = "is_aligned is checked before the pointer is dereferenced")]
                let threads_ptr =
                    unsafe { base.add(header_end) }.cast::<SYSTEM_THREAD_INFORMATION>();
                if !threads_ptr.is_aligned() {
                    break;
                }
                // SAFETY: threads_ptr is aligned, disjoint from entry, and header_end..threads_end lies within listing.
                unsafe { std::slice::from_raw_parts(threads_ptr, count) }
            };
            let threads: Vec<Thread> = raw_threads
                .iter()
                .map(|thread| Thread {
                    state: thread.ThreadState,
                    wait_reason: thread.WaitReason,
                })
                .collect();
            let pid = entry.UniqueProcessId as usize as u32;
            let (deleting, signalled) = exit_facts(pid);
            let game = GameProcess {
                pid,
                start_time: u64::from_le_bytes(entry.Reserved1[24..32].try_into().unwrap()),
                state: classify(&threads, deleting, signalled),
            };
            on_match(game, &threads);
        }
        if entry.NextEntryOffset == 0 {
            break;
        }
        let Some(next) = offset.checked_add(entry.NextEntryOffset as usize) else {
            break;
        };
        offset = next;
    }
    Ok(())
}

fn system_listing(class: SYSTEM_INFORMATION_CLASS) -> Result<Vec<u64>, String> {
    let mut needed = 0u32;
    let mut buffer: Vec<u64> = Vec::new();
    loop {
        let bytes = (buffer.len() * size_of::<u64>()) as u32;
        let status = unsafe {
            NtQuerySystemInformation(
                class,
                buffer.as_mut_ptr().cast(),
                bytes,
                &raw mut needed,
            )
        };
        match status {
            0 if !buffer.is_empty() => return Ok(buffer),
            0 | STATUS_INFO_LENGTH_MISMATCH => {
                buffer = vec![0; (needed as usize).div_ceil(size_of::<u64>()).max(1)];
            }
            status => return Err(format!("listing processes failed with status {status:#x}")),
        }
    }
}

fn exit_facts(pid: u32) -> (bool, bool) {
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    let Ok(handle) = Handle::new(raw) else {
        let gone = unsafe { GetLastError() } == ERROR_INVALID_PARAMETER;
        return (gone, gone);
    };
    #[repr(C)]
    struct ExtendedBasicInformation {
        size: usize,
        basic: [usize; 6],
        flags: u32,
    }
    const PROCESS_DELETING: u32 = 1 << 2;
    let mut information = ExtendedBasicInformation {
        size: size_of::<ExtendedBasicInformation>(),
        basic: [0; 6],
        flags: 0,
    };
    let deleting = unsafe {
        NtQueryInformationProcess(
            handle.0,
            ProcessBasicInformation,
            ptr::from_mut(&mut information).cast(),
            size_of::<ExtendedBasicInformation>() as u32,
            ptr::null_mut(),
        )
    } == 0
        && information.flags & PROCESS_DELETING != 0;
    (deleting, handle.signaled().unwrap_or(false))
}

pub fn local_clock(filetime: u64) -> Option<(u16, u16)> {
    let universal = FILETIME {
        dwLowDateTime: filetime as u32,
        dwHighDateTime: (filetime >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    (unsafe { FileTimeToSystemTime(&raw const universal, &raw mut utc) } != 0
        && unsafe { SystemTimeToTzSpecificLocalTime(ptr::null(), &raw const utc, &raw mut local) } != 0)
        .then_some((local.wHour, local.wMinute))
}

pub struct Module {
    pub base: usize,
    pub path: PathBuf,
}

#[derive(Default)]
pub struct Images {
    pub modules: Vec<Module>,
    pub unnamed: Option<String>,
}

struct Loading {
    pid: u32,
    start_time: u64,
    thread: Handle,
}
// SAFETY: a thread handle may be waited on and closed from any thread.
unsafe impl Send for Loading {}

static LOADING: std::sync::Mutex<Vec<Loading>> = std::sync::Mutex::new(Vec::new());

fn still_loading() -> std::sync::MutexGuard<'static, Vec<Loading>> {
    let mut loading = LOADING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    loading.retain(|left| !left.thread.signaled().unwrap_or(false));
    loading
}

pub fn collector_still_loading(pid: u32, start_time: u64) -> bool {
    still_loading().iter().any(|left| (left.pid, left.start_time) == (pid, start_time))
}

pub struct Process {
    pub handle: Handle,
    pub pid: u32,
    pub path: PathBuf,
    pub start_time: u64,
}
impl Process {
    pub fn open(pid: u32, inject: bool) -> Result<Self, String> {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION
            | PROCESS_VM_READ
            | PROCESS_SYNCHRONIZE
            | if inject {
                PROCESS_CREATE_THREAD
                    | PROCESS_QUERY_INFORMATION
                    | PROCESS_VM_OPERATION
                    | PROCESS_VM_WRITE
            } else {
                0
            };
        let handle = Handle::new(unsafe { OpenProcess(rights, 0, pid) })?;
        let mut buffer = vec![0; 32768];
        let mut len = buffer.len() as u32;
        if unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &raw mut len) } == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        let path = PathBuf::from(OsString::from_wide(&buffer[..len as usize]));
        let mut times = [FILETIME::default(); 4];
        if unsafe {
            GetProcessTimes(
                handle.0,
                &raw mut times[0],
                &raw mut times[1],
                &raw mut times[2],
                &raw mut times[3],
            )
        } == 0
        {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(Self {
            handle,
            pid,
            path,
            start_time: (u64::from(times[0].dwHighDateTime) << 32)
                | u64::from(times[0].dwLowDateTime),
        })
    }

    pub fn open_selected(game: &GameProcess, inject: bool) -> Result<Option<Self>, String> {
        match Self::open(game.pid, inject) {
            Ok(process) => Ok((process.start_time == game.start_time).then_some(process)),
            Err(_) if !game_present(game.pid, game.start_time)? => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn process_block(&self) -> Result<usize, String> {
        // SAFETY: the structure holds integers and pointers, for which zero is a value.
        let mut information: PROCESS_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is open, and the call writes at most the size passed into the local.
        let status = unsafe {
            NtQueryInformationProcess(
                self.handle.0,
                ProcessBasicInformation,
                ptr::from_mut(&mut information).cast(),
                size_of::<PROCESS_BASIC_INFORMATION>() as u32,
                ptr::null_mut(),
            )
        };
        if status != 0 {
            return Err(format!("the game's process block could not be located (status {status:#x})"));
        }
        match information.PebBaseAddress as usize {
            0 => Err("the game has no process block yet".into()),
            block => Ok(block),
        }
    }

    fn pointer(&self, at: usize) -> Result<usize, String> {
        let (mut value, mut read) = (0_usize, 0);
        // SAFETY: the address is only read in the other process, where the call checks it; it writes at most one usize into the local.
        if unsafe {
            ReadProcessMemory(
                self.handle.0,
                at as *const c_void,
                ptr::from_mut(&mut value).cast(),
                size_of::<usize>(),
                &raw mut read,
            )
        } == 0
            || read != size_of::<usize>()
        {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(value)
    }

    pub fn image_base(&self) -> Result<usize, String> {
        const IMAGE_BASE_ADDRESS: usize = 0x10;
        let base = self.pointer(self.process_block()?.wrapping_add(IMAGE_BASE_ADDRESS))?;
        if self.image_at(base)? {
            Ok(base)
        } else {
            Err("the game's process block names no module of the game".into())
        }
    }

    fn loaded_bases(&self) -> Result<Vec<usize>, String> {
        const LOADER_DATA: usize = 0x18;
        const IN_LOAD_ORDER: usize = 0x10;
        const MODULE_BASE: usize = 0x30;
        const MOST: usize = 1 << 16;
        let head = self
            .pointer(self.process_block()?.wrapping_add(LOADER_DATA))?
            .wrapping_add(IN_LOAD_ORDER);
        let mut bases = Vec::new();
        let mut entry = self.pointer(head)?;
        while entry != head {
            if entry == 0 || bases.len() == MOST {
                return Err("the game's list of loaded modules could not be read to its end".into());
            }
            bases.push(self.pointer(entry.wrapping_add(MODULE_BASE))?);
            entry = self.pointer(entry)?;
        }
        Ok(bases)
    }

    fn region(&self, address: usize) -> Result<Option<MEMORY_BASIC_INFORMATION>, String> {
        // SAFETY: the structure holds integers and pointers, for which zero is a value.
        let mut region: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the address is only looked up in the other process; the call writes at most the size passed into the local.
        if unsafe {
            VirtualQueryEx(
                self.handle.0,
                address as *const c_void,
                &raw mut region,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        } != 0
        {
            return Ok(Some(region));
        }
        // SAFETY: the call reads this thread's own error.
        match unsafe { GetLastError() } {
            ERROR_INVALID_PARAMETER => Ok(None),
            error => Err(io::Error::from_raw_os_error(error as i32).to_string()),
        }
    }

    fn mapped_file(&self, base: usize) -> io::Result<PathBuf> {
        let mut name = vec![0; 32768];
        // SAFETY: the address is only looked up in the other process; the call writes at most the length passed into the buffer.
        let len = unsafe {
            GetMappedFileNameW(
                self.handle.0,
                base as *const c_void,
                name.as_mut_ptr(),
                name.len() as u32,
            )
        } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut path = OsString::from(r"\\?\GLOBALROOT");
        path.push(OsString::from_wide(&name[..len]));
        Ok(PathBuf::from(path))
    }

    fn image_at(&self, base: usize) -> Result<bool, String> {
        Ok(self
            .region(base)?
            .is_some_and(|region| region.Type == MEM_IMAGE && region.AllocationBase as usize == base))
    }

    pub fn images(&self) -> Result<Images, String> {
        const LOOKS: u32 = 20;
        const BETWEEN_LOOKS: Duration = Duration::from_millis(5);
        let mut found = Images::default();
        let mut unnamed = Vec::new();
        let (mut address, mut last) = (0, None);
        while let Some(region) = self.region(address)? {
            let base = region.AllocationBase as usize;
            if region.Type == MEM_IMAGE && last != Some(base) {
                last = Some(base);
                match self.mapped_file(base) {
                    Ok(path) => found.modules.push(Module { base, path }),
                    Err(_) => unnamed.push(base),
                }
            }
            address = (region.BaseAddress as usize)
                .checked_add(region.RegionSize)
                .filter(|next| *next > address)
                .ok_or("the game's address space could not be read to its end")?;
        }
        for look in 0..LOOKS {
            found.unnamed = None;
            let mut left = Vec::new();
            for base in std::mem::take(&mut unnamed) {
                match self.mapped_file(base) {
                    Ok(path) => found.modules.push(Module { base, path }),
                    Err(error) if self.image_at(base)? => {
                        found.unnamed = Some(format!("a module at {base:#x} in the game can't be named: {error}"));
                        left.push(base);
                    }
                    Err(_) => {}
                }
            }
            unnamed = left;
            if unnamed.is_empty() || look + 1 == LOOKS {
                break;
            }
            std::thread::sleep(BETWEEN_LOOKS);
        }
        Ok(found)
    }

    pub fn module_in_use(&self, name: &str, here: usize) -> Result<usize, String> {
        let loaded = self.loaded_bases()?;
        let named = |image: &&Module| {
            loaded.contains(&image.base)
                && image.path.file_name().is_some_and(|mapped| mapped.to_string_lossy().eq_ignore_ascii_case(name))
        };
        let images = self.images()?;
        let bases: Vec<usize> = images.modules.iter().filter(named).map(|image| image.base).collect();
        match bases.as_slice() {
            [] => Err(images.unnamed.unwrap_or_else(|| format!("{name} is not loaded in the game"))),
            [base] => Ok(*base),
            several if several.contains(&here) => Ok(here),
            several => Err(format!("{name} is loaded {} times in the game, and it is unclear which one is in use", several.len())),
        }
    }

    pub fn has_module(&self, path: &Path) -> Result<bool, String> {
        let expected = path.canonicalize().map_err(|e| e.to_string())?;
        let same = |left: &OsStr, right: &OsStr| {
            left.to_string_lossy().eq_ignore_ascii_case(&right.to_string_lossy())
        };
        let name = expected.file_name().ok_or("the module's path names no file")?;
        let images = self.images()?;
        for image in &images.modules {
            if image.path.file_name().is_some_and(|mapped| same(mapped, name)) {
                let mapped = image
                    .path
                    .canonicalize()
                    .map_err(|error| format!("{}: {error}", image.path.display()))?;
                if same(mapped.as_os_str(), expected.as_os_str()) {
                    return Ok(true);
                }
            }
        }
        images.unnamed.map_or(Ok(false), Err)
    }

    pub fn inject(&self, dll: &Path, cancelled: impl Fn() -> bool) -> Result<(), String> {
        let dll = dll.canonicalize().map_err(|e| e.to_string())?;
        let path = wide(dll.as_os_str());
        let bytes = path.len() * 2;
        let remote = unsafe {
            VirtualAllocEx(
                self.handle.0,
                ptr::null(),
                bytes,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if remote.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let mut may_free = true;
        let result = (|| {
            let mut written = 0;
            if unsafe {
                WriteProcessMemory(
                    self.handle.0,
                    remote,
                    path.as_ptr().cast(),
                    bytes,
                    &raw mut written,
                )
            } == 0
                || written != bytes
            {
                return Err(io::Error::last_os_error().to_string());
            }
            let kernel = unsafe { GetModuleHandleW(wide(OsStr::new("kernel32.dll")).as_ptr()) };
            let loader = unsafe { GetProcAddress(kernel, c"LoadLibraryW".as_ptr().cast()) }
                .ok_or("LoadLibraryW export absent")?;
            let mut owner = ptr::null_mut();
            if unsafe {
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                        | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                    loader as *const u16,
                    &raw mut owner,
                )
            } == 0
            {
                return Err(io::Error::last_os_error().to_string());
            }
            let mut name = vec![0; 32768];
            let len = unsafe { GetModuleFileNameW(owner, name.as_mut_ptr(), name.len() as u32) };
            if len == 0 || len as usize == name.len() {
                return Err("loader owner path unavailable".into());
            }
            let owner_path = PathBuf::from(OsString::from_wide(&name[..len as usize]));
            let owner_name = owner_path
                .file_name()
                .ok_or("loader owner has no name")?
                .to_string_lossy();
            let remote_loader = self
                .module_in_use(&owner_name, owner as usize)?
                .checked_add(
                    (loader as usize)
                        .checked_sub(owner as usize)
                        .ok_or("loader RVA underflow")?,
                )
                .ok_or("remote loader overflow")?;
            let entry: unsafe extern "system" fn(*mut c_void) -> u32 =
                unsafe { std::mem::transmute(remote_loader) };
            let thread = Handle::new(unsafe {
                CreateRemoteThread(
                    self.handle.0,
                    ptr::null(),
                    0,
                    Some(entry),
                    remote,
                    0,
                    ptr::null_mut(),
                )
            })?;
            may_free = false;
            let deadline = Instant::now() + Duration::from_secs(120);
            let left = loop {
                match thread.signaled() {
                    Ok(true) => break None,
                    Ok(false) => {}
                    Err(error) => break Some(error),
                }
                if cancelled() {
                    break Some("injection cancelled; delayed collector will see the cancellation marker; remote argument retained until process exit".into());
                }
                if Instant::now() >= deadline {
                    break Some("LoadLibraryW timed out; its remote argument remains allocated until process exit".into());
                }
                if self.handle.signaled().unwrap_or(false) {
                    break Some("game exited during injection".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            if let Some(error) = left {
                still_loading().push(Loading { pid: self.pid, start_time: self.start_time, thread });
                return Err(error);
            }
            may_free = true;
            if !self.has_module(&dll)? {
                return Err("LoadLibraryW returned but collector module is absent".into());
            }
            Ok(())
        })();
        if may_free {
            unsafe {
                VirtualFreeEx(self.handle.0, remote, 0, MEM_RELEASE);
            }
        }
        result
    }
}

pub struct ProcessMemory<'a>(pub &'a Handle);

impl engine_native_memory::Memory for ProcessMemory<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        let mut read = 0;
        (unsafe {
            ReadProcessMemory(
                self.0.0,
                address as *const c_void,
                destination.as_mut_ptr().cast(),
                destination.len(),
                &raw mut read,
            )
        }) != 0
            && read == destination.len()
    }

    fn prefetch(&self, _address: usize, _len: usize) {}
}

pub struct Event {
    pub handle: Handle,
}
// SAFETY: an event handle may be signalled, reset and waited on from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    pub fn open(name: &str) -> Result<Self, String> {
        Ok(Self {
            handle: Handle::new(unsafe {
                OpenEventW(
                    EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                    0,
                    wide(OsStr::new(name)).as_ptr(),
                )
            })?,
        })
    }
    pub fn new(name: &str) -> Result<Self, String> {
        Ok(Self {
            handle: Handle::new(unsafe {
                CreateEventW(ptr::null(), 1, 0, wide(OsStr::new(name)).as_ptr())
            })?,
        })
    }
    pub fn set(&self) -> Result<(), String> {
        if unsafe { SetEvent(self.handle.0) } == 0 {
            Err(io::Error::last_os_error().to_string())
        } else {
            Ok(())
        }
    }
}

pub struct Claim {
    _held: Handle,
}

impl Claim {
    pub fn take(name: &str) -> Result<Option<Self>, String> {
        let name = wide(OsStr::new(name));
        unsafe { SetLastError(0) };
        let raw = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        let error = unsafe { GetLastError() };
        if raw.is_null() {
            return if error == ERROR_ACCESS_DENIED {
                Ok(None)
            } else {
                Err(io::Error::from_raw_os_error(error as i32).to_string())
            };
        }
        let handle = Handle(raw);
        Ok((error != ERROR_ALREADY_EXISTS).then_some(Self { _held: handle }))
    }
}
