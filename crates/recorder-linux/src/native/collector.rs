use engine_sites::{
    Rva,
    linux::{Located, event_sites, observation::*},
};
use std::{
    env,
    ffi::OsString,
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{fs::FileExt, process::CommandExt},
    },
    process::{Child, Command},
    sync::{Arc, atomic::Ordering},
};

pub(in crate::native) struct Collector {
    channel: Channel,
}

pub(super) fn library() -> io::Result<File> {
    let path = env::current_exe()?.with_file_name(LIBRARY);
    File::open(&path).map_err(|error| {
        io::Error::other(format!(
            "Cannot load {}: {error}. Reinstall BattlePlan.",
            path.display()
        ))
    })
}

pub(super) fn launch(command: &mut Command, library: File) -> io::Result<(Child, Arc<Collector>)> {
    // SAFETY: the name is a valid C string. The new descriptor is private to this launch.
    let fd = unsafe {
        libc::memfd_create(
            c"BattlePlan events".as_ptr(),
            libc::MFD_ALLOW_SEALING | libc::MFD_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: memfd_create just returned a fresh descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    file.set_len(size_of::<Control>() as u64)?;
    // SAFETY: F_ADD_SEALS takes a scalar bit mask on this owned memfd.
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, SEALS) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let channel = Channel::map(&file)?;
    channel
        .control()
        .parent
        .store(std::process::id(), Ordering::Relaxed);
    channel.control().version.store(VERSION, Ordering::Release);
    let lib = library.as_raw_fd();
    let mut preload = OsString::from(format!("/proc/self/fd/{lib}"));
    if let Some(previous) = env::var_os("LD_PRELOAD").filter(|value| !value.is_empty()) {
        preload.push(":");
        preload.push(previous);
    }
    command
        .env("LD_PRELOAD", preload)
        .env(DESCRIPTOR, format!("{fd}:{lib}"));
    // SAFETY: only the child's descriptor flags are changed, using async-signal-safe fcntl.
    unsafe {
        command.pre_exec(move || {
            for descriptor in [fd, lib] {
                if libc::fcntl(descriptor, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok((child, Arc::new(Collector { channel })))
}

pub(in crate::native) struct Recording(Arc<Collector>);

impl Drop for Recording {
    fn drop(&mut self) {
        self.0.channel.control().disarm();
    }
}

impl Collector {
    pub(in crate::native) fn ready(&self, pid: libc::pid_t) -> bool {
        let control = self.channel.control();
        control.pid.load(Ordering::Acquire) == pid as u32
            && control.interrupted.load(Ordering::Acquire) == 0
    }

    pub(in crate::native) fn start(self: &Arc<Self>) -> Recording {
        self.channel.control().arm();
        Recording(self.clone())
    }

    pub(in crate::native) fn heartbeat(&self) {
        self.channel
            .control()
            .heartbeat
            .fetch_add(1, Ordering::Release);
    }

    pub(in crate::native) fn schedule(&self, sites: [Option<Rva>; 4]) {
        for (slot, site) in self.channel.control().scheduled.iter().zip(sites) {
            slot.store(
                site.map_or(0, |key| (key.0 | SCHEDULED_SITE) as u32),
                Ordering::Release,
            );
        }
    }

    pub(in crate::native) fn accounted(&self) -> Result<(), &'static str> {
        let control = self.channel.control();
        if control.interrupted.load(Ordering::Acquire) != 0
            || !control.pending()
            || control.received.load(Ordering::Acquire) + control.cancelled.load(Ordering::Acquire)
                != control.attempted.load(Ordering::Acquire)
        {
            return Err("native event observation interrupted");
        }
        Ok(())
    }

    pub(in crate::native) fn next(
        &self,
        memory: &File,
        image: &Located,
    ) -> io::Result<Option<Hit<'_>>> {
        let control = self.channel.control();
        if !control.pending() {
            return Ok(None);
        }
        let hit = Hit::read(memory, image, &self.channel)?;
        control.received.fetch_add(1, Ordering::Release);
        Ok(Some(hit))
    }
}

pub(in crate::native) struct Hit<'a> {
    pub(in crate::native) site: Rva,
    pub(in crate::native) regs: libc::user_regs_struct,
    channel: &'a Channel,
}

impl Drop for Hit<'_> {
    fn drop(&mut self) {
        self.channel.control().resume();
    }
}

impl<'a> Hit<'a> {
    fn read(memory: &File, image: &Located, channel: &'a Channel) -> io::Result<Self> {
        let frame = channel.control().frame.load(Ordering::Relaxed);
        let mut bytes = [0; SAVED_WORDS * 8];
        memory.read_exact_at(&mut bytes, frame)?;
        let [
            r15,
            r14,
            r13,
            r12,
            r11,
            r10,
            r9,
            r8,
            rbp,
            rsi,
            rdi,
            rdx,
            rcx,
            rbx,
            rax,
            eflags,
            _,
            key,
        ] = std::array::from_fn(|i| u64::from_ne_bytes(bytes[i * 8..][..8].try_into().unwrap()));
        let site = Rva(key as usize & !SCHEDULED_SITE);
        let rip = image
            .at(site)
            .filter(|_| event_sites().any(|key| key == site))
            .ok_or_else(|| io::Error::other("Unknown native observation site"))?;
        // SAFETY: the Linux register record contains only integer words. Unused segment registers are zero.
        let regs = libc::user_regs_struct {
            r15,
            r14,
            r13,
            r12,
            r11,
            r10,
            r9,
            r8,
            rbp,
            rsi,
            rdi,
            rdx,
            rcx,
            rbx,
            rax,
            eflags,
            rip: rip as u64,
            rsp: frame + (size_of_val(&bytes) + RED_ZONE) as u64,
            ..unsafe { std::mem::zeroed() }
        };
        Ok(Self {
            site,
            regs,
            channel,
        })
    }
}
