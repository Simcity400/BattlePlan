#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

mod sites;
#[cfg(test)]
mod tests;

use engine_sites::linux::{
    Layout, Located, event_sites,
    observation::{ARMED, Channel, Control, DESCRIPTOR, PENDING, SCHEDULED_SITE, VERSION},
    scheduled,
};
use std::{
    arch::naked_asm,
    env,
    fs::{self, File},
    io,
    mem::offset_of,
    os::fd::FromRawFd,
    os::unix::fs::MetadataExt,
    sync::atomic::{AtomicPtr, Ordering},
};

static CONTROL: AtomicPtr<Control> = AtomicPtr::new(std::ptr::null_mut());

#[used]
#[unsafe(link_section = ".init_array")]
static START: extern "C" fn() = start;

extern "C" fn start() {
    let Some(descriptors) = env::var(DESCRIPTOR).ok() else {
        return;
    };
    let Some((shared, library)) = descriptors.split_once(':') else {
        return;
    };
    let (Ok(shared), Ok(library)) = (shared.parse::<i32>(), library.parse::<i32>()) else {
        return;
    };
    let prefix = format!("/proc/self/fd/{library}");
    let Some(preload) = env::var_os("LD_PRELOAD") else {
        return;
    };
    let Some(rest) = preload.as_encoded_bytes().strip_prefix(prefix.as_bytes()) else {
        return;
    };
    if shared <= 2 || library <= 2 || shared == library || (!rest.is_empty() && rest[0] != b':') {
        return;
    }
    // SAFETY: the loader runs this constructor before main, with the two
    // inherited descriptors reserved by the launching recorder.
    let channel = unsafe {
        env::remove_var(DESCRIPTOR);
        if let Some(previous) = rest.strip_prefix(b":") {
            use std::os::unix::ffi::OsStrExt;
            env::set_var("LD_PRELOAD", std::ffi::OsStr::from_bytes(previous));
        } else {
            env::remove_var("LD_PRELOAD");
        }
        drop(File::from_raw_fd(library));
        Channel::map(&File::from_raw_fd(shared))
    };
    let Ok(channel) = channel else { return };
    let control = channel.control();
    // SAFETY: getppid has no arguments.
    if control.version.load(Ordering::Acquire) != VERSION
        || control.parent.load(Ordering::Relaxed) != unsafe { libc::getppid() } as u32
        || control.gate.load(Ordering::Relaxed) != 0
    {
        return;
    }
    let result = install();
    if let Err(reason) = result {
        control.interrupted.store(1, Ordering::Release);
        eprintln!("Native event collector initialization failed: {reason}");
        return;
    }
    CONTROL.store(std::ptr::from_ref(control).cast_mut(), Ordering::Release);
    control.pid.store(std::process::id(), Ordering::Release);
    std::mem::forget(channel);
}

fn install() -> io::Result<()> {
    let bytes = fs::read("/proc/self/exe")?;
    let layout = Layout::verify(&bytes).map_err(io::Error::other)?;
    let file = fs::metadata("/proc/self/exe")?;
    let maps = fs::read_to_string("/proc/self/maps")?;
    let mut base = None;
    let mut text = Vec::new();
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let (Some(range), Some(mode), Some(offset), Some(device), Some(inode)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        let expected = format!(
            "{:02x}:{:02x}",
            libc::major(file.dev()),
            libc::minor(file.dev())
        );
        if device != expected || inode.parse::<u64>().ok() != Some(file.ino()) {
            continue;
        }
        let Some((start, end)) = range.split_once('-') else {
            continue;
        };
        let start = usize::from_str_radix(start, 16).map_err(io::Error::other)?;
        let end = usize::from_str_radix(end, 16).map_err(io::Error::other)?;
        let offset = usize::from_str_radix(offset, 16).map_err(io::Error::other)?;
        if offset == 0 {
            base = Some(start);
        }
        if mode == "r-xp" {
            text.push((start..end, offset));
        }
    }
    let image = base
        .and_then(|base| layout.locate(base))
        .ok_or_else(|| io::Error::other("Missing native game image"))?;
    check_text(&image, &text)?;
    // SAFETY: startup precedes game execution. The ELF, private text and
    // observation sites have been verified. The callback lives until exit.
    unsafe { sites::install(&image, &bytes, observe as *const () as usize) }
}

fn check_text(image: &Located, text: &[(std::ops::Range<usize>, usize)]) -> io::Result<()> {
    for site in event_sites().chain(scheduled::locations()) {
        let address = image
            .at(site)
            .ok_or_else(|| io::Error::other("Missing native site"))?;
        if !text.iter().any(|(range, offset)| {
            range.contains(&address)
                && range.end - address >= 20
                && image.file_offset(site) == Some(address - range.start + offset)
        }) {
            return Err(io::Error::other(
                "Native event outside private executable text",
            ));
        }
    }
    Ok(())
}

#[unsafe(naked)]
unsafe extern "C" fn observe() {
    naked_asm!(
        "endbr64",
        "pushfq",
        "push rax",
        "mov rax, [rip + {control}]",
        "test rax, rax",
        "jz 9f",
        "test dword ptr [rax + {gate}], {armed}",
        "jz 9f",
        "test dword ptr [rsp + 24], {scheduled_site}",
        "jz 3f",
        "push rcx",
        "mov ecx, [rsp + 32]",
        "cmp ecx, [rax + {scheduled}]",
        "je 2f",
        "cmp ecx, [rax + {scheduled} + 4]",
        "je 2f",
        "cmp ecx, [rax + {scheduled} + 8]",
        "je 2f",
        "cmp ecx, [rax + {scheduled} + 12]",
        "2:",
        "pop rcx",
        "jne 9f",
        "3:",
        "push rbx", "push rcx", "push rdx", "push rdi", "push rsi", "push rbp",
        "push r8", "push r9", "push r10", "push r11",
        "push r12", "push r13", "push r14", "push r15",
        "mov rbx, rax",
        "mov r13d, [rbx + {gate}]",
        "test r13d, {armed}",
        "jz 8f",
        "test r13d, {pending}",
        "jnz 7f",
        "mov eax, {gettid}",
        "syscall",
        "cmp eax, [rbx + {pid}]",
        "jne 7f",
        "lock inc qword ptr [rbx + {attempted}]",
        "mov [rbx + {frame}], rsp",
        "mov eax, r13d",
        "or r13d, {pending}",
        "lock cmpxchg dword ptr [rbx + {gate}], r13d",
        "je 4f",
        "lock dec qword ptr [rbx + {attempted}]",
        "jmp 8f",
        "4:",
        "mov r12d, [rbx + {heartbeat}]",
        "sub rsp, 16",
        "mov edi, {monotonic}",
        "mov rsi, rsp",
        "mov eax, {gettime}",
        "syscall",
        "test rax, rax",
        "jnz 6f",
        "add qword ptr [rsp], 3",
        "5:",
        "lea rdi, [rbx + {gate}]",
        "mov esi, {wait}",
        "mov edx, r13d",
        "mov r10, rsp",
        "mov r9d, -1",
        "mov eax, {futex}",
        "syscall",
        "cmp [rbx + {gate}], r13d",
        "jne 6f",
        "test rax, rax",
        "jz 5b",
        "cmp rax, -{eintr}",
        "je 5b",
        "6:",
        "add rsp, 16",
        "cmp [rbx + {gate}], r13d",
        "jne 8f",
        "cmp r12d, [rbx + {heartbeat}]",
        "jne 4b",
        "mov eax, r13d",
        "xor edx, edx",
        "lock cmpxchg dword ptr [rbx + {gate}], edx",
        "jne 8f",
        "7:",
        "mov dword ptr [rbx + {interrupted}], 1",
        "8:",
        "pop r15", "pop r14", "pop r13", "pop r12",
        "pop r11", "pop r10", "pop r9", "pop r8",
        "pop rbp", "pop rsi", "pop rdi", "pop rdx", "pop rcx", "pop rbx",
        "9:",
        "pop rax",
        "popfq",
        "ret",
        control = sym CONTROL,
        scheduled_site = const SCHEDULED_SITE,
        scheduled = const offset_of!(Control, scheduled),
        heartbeat = const offset_of!(Control, heartbeat),
        gate = const offset_of!(Control, gate),
        armed = const ARMED,
        pending = const PENDING,
        pid = const offset_of!(Control, pid),
        attempted = const offset_of!(Control, attempted),
        frame = const offset_of!(Control, frame),
        interrupted = const offset_of!(Control, interrupted),
        gettid = const libc::SYS_gettid,
        futex = const libc::SYS_futex,
        wait = const libc::FUTEX_WAIT_BITSET,
        monotonic = const libc::CLOCK_MONOTONIC,
        gettime = const libc::SYS_clock_gettime,
        eintr = const libc::EINTR,
    )
}
