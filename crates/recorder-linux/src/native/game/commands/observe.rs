mod charges;
mod combat;
mod daily;
use super::{Context, Game, Mode, Update};
use crate::native::game::politics::power::Charge;
use engine_native_parts::cin_game_idler;
use engine_sites::linux::{
    EXECUTE_BATCHED_COMMAND, EXECUTE_IMMEDIATE_COMMAND, HOURLY_PROGRESS_RESET, PEACE_FINALIZER,
};
use std::{
    io::{self, Read},
    mem::MaybeUninit,
    os::fd::{AsRawFd, FromRawFd},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};

const HW_BREAKPOINT_W: u32 = 2;
const HW_BREAKPOINT_X: u32 = 4;
const PERF_TYPE_BREAKPOINT: u32 = 5;
const PINNED: u64 = 1 << 2;
const EXCLUDE_KERNEL: u64 = 1 << 5;
const EXCLUDE_HYPERVISOR: u64 = 1 << 6;
const REMOVE_ON_EXEC: u64 = 1 << 36;
const SIGTRAP: u64 = 1 << 37;
const PERF_FLAG_FD_CLOEXEC: u32 = 8;
const PERF_EVENT_IOC_DISABLE: libc::c_ulong = 0x2401;
const PERF_EVENT_IOC_MODIFY_ATTRIBUTES: libc::c_ulong = 0x4008_240b;
const TRAP_PERF: i32 = 6;
const POLL_INTERVAL: Duration = Duration::from_micros(100);

#[repr(C)]
struct Attribute {
    kind: u32,
    size: u32,
    config: u64,
    period: u64,
    sample_type: u64,
    read_format: u64,
    flags: u64,
    wakeup: u32,
    breakpoint_type: u32,
    address: usize,
    length: usize,
    unused: [u64; 6],
    signal_data: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Watch {
    address: usize,
    length: usize,
    kind: u32,
}

impl Watch {
    fn write(address: usize, length: usize) -> Self {
        Self {
            address,
            length,
            kind: HW_BREAKPOINT_W,
        }
    }

    fn execute(address: usize) -> Self {
        Self {
            address,
            length: size_of::<usize>(),
            kind: HW_BREAKPOINT_X,
        }
    }

    fn attribute(self) -> Attribute {
        Attribute {
            kind: PERF_TYPE_BREAKPOINT,
            size: size_of::<Attribute>() as u32,
            config: 0,
            period: 1,
            sample_type: 0,
            read_format: 0,
            flags: PINNED | EXCLUDE_KERNEL | EXCLUDE_HYPERVISOR | REMOVE_ON_EXEC | SIGTRAP,
            wakeup: 0,
            breakpoint_type: self.kind,
            address: self.address,
            length: self.length,
            unused: [0; 6],
            signal_data: self.address as u64,
        }
    }
}

struct Event {
    file: std::fs::File,
    watch: Watch,
    cookie: usize,
}

impl Event {
    fn execute(&mut self, game: &Game, site: engine_sites::Rva) -> io::Result<()> {
        self.retarget(Watch::execute(game.site(site).map_err(io::Error::other)?))
    }

    fn retarget(&mut self, watch: Watch) -> io::Result<()> {
        if self.watch == watch {
            return Ok(());
        }
        let mut attr = watch.attribute();
        attr.signal_data = self.cookie as u64;
        // SAFETY: the stopped child's perf fd accepts this PERF_ATTR_SIZE_VER7
        // record for a hardware breakpoint. The kernel copies it synchronously.
        if unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                PERF_EVENT_IOC_MODIFY_ATTRIBUTES,
                &raw const attr,
            )
        } < 0
        {
            return Err(io::Error::last_os_error());
        }
        self.watch = watch;
        Ok(())
    }

    fn disable(&self) -> io::Result<()> {
        // SAFETY: this fd comes from perf_event_open. DISABLE takes no pointer.
        if unsafe { libc::ioctl(self.file.as_raw_fd(), PERF_EVENT_IOC_DISABLE, 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn count(&self) -> io::Result<u64> {
        let mut bytes = [0; 8];
        (&self.file).read_exact(&mut bytes)?;
        Ok(u64::from_ne_bytes(bytes))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = self.disable();
    }
}

fn event(pid: libc::pid_t, watch: Watch) -> io::Result<Event> {
    let attr = watch.attribute();
    // SAFETY: attr is the 128-byte Linux PERF_ATTR_SIZE_VER7 layout on x86-64.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_perf_event_open,
            &raw const attr,
            pid,
            -1,
            -1,
            PERF_FLAG_FD_CLOEXEC,
        )
    };
    if fd < 0 {
        let error = io::Error::last_os_error();
        let hint = if error.kind() == io::ErrorKind::PermissionDenied {
            " Check kernel.perf_event_paranoid with your system administrator or use Steam Proton."
        } else {
            ""
        };
        return Err(io::Error::new(
            error.kind(),
            format!("Cannot open Linux performance events ({error}).{hint}"),
        ));
    }
    // SAFETY: the successful syscall returned a new file descriptor.
    let file = unsafe { std::fs::File::from_raw_fd(fd as i32) };
    Ok(Event {
        file,
        watch,
        cookie: watch.address,
    })
}

struct Child {
    charge: Option<Box<Charge>>,
    pid: libc::pid_t,
    batch: usize,
    immediate: usize,
    hourly: usize,
    daily: daily::Schedule,
}

impl Child {
    fn new(context: &Context) -> io::Result<Self> {
        let game: &Game = &context.game;
        let batch = game
            .site(EXECUTE_BATCHED_COMMAND)
            .map_err(io::Error::other)?;
        let immediate = game
            .site(EXECUTE_IMMEDIATE_COMMAND)
            .map_err(io::Error::other)?;
        let executing = context.session + super::EXECUTING;
        let finalizer = game.site(PEACE_FINALIZER).map_err(io::Error::other)?;
        let pause = context.idler + cin_game_idler::PAUSED;
        const { assert!(super::super::TICK_PROGRESS + 4 == super::super::SPEED) };
        let progress = context.state + super::super::TICK_PROGRESS;
        let hourly = game.site(HOURLY_PROGRESS_RESET).map_err(io::Error::other)?;
        let normal = [
            Watch::write(executing, 1),
            Watch::execute(finalizer),
            Watch::write(pause, 1),
            Watch::write(progress, 8),
        ];
        Ok(Self {
            charge: None,
            pid: game.pid,
            batch,
            immediate,
            hourly,
            daily: daily::Schedule::new(normal),
        })
    }

    fn arm(&mut self, context: &mut Context) -> io::Result<[Event; 4]> {
        let normal = self.daily.normal;
        let mut events = [
            event(self.pid, normal[0])?,
            event(self.pid, normal[1])?,
            event(self.pid, normal[2])?,
            event(self.pid, normal[3])?,
        ];
        let production = self.daily.probe(&context.game, &mut events[3])?;
        context.begin(production).map_err(io::Error::other)?;
        Ok(events)
    }

    fn capture(
        &mut self,
        context: &mut Context,
        events: &mut [Event; 4],
        marker: usize,
    ) -> io::Result<bool> {
        let [executing, finalizer, pause, progress] = self.daily.normal.map(|watch| watch.address);
        let regs = self.registers()?;
        if marker == executing {
            let mut update = self.command(context, &regs);
            if let Ok(Update::Command(accepted)) = &mut update
                && let Some(read) = accepted.charge.take()
                && self.daily.can_retarget()
            {
                match read.and_then(|charge| charge.arm(&context.game, &mut events[0])) {
                    Ok(charge) => self.charge = Some(charge),
                    Err(reason) => context.publish(Ok(Update::Charge(Err(reason)))),
                }
            }
            let boundary = match &update {
                Ok(event) => self.daily.command(context, events, regs.rsp, event)?,
                Err(_) => false,
            };
            context.publish(update);
            return Ok(boundary);
        }
        if marker == finalizer {
            let settlement = if regs.rip == finalizer as u64 {
                context.settlement(regs.rbx as usize)
            } else {
                Err("unexpected native peace finalizer")
            };
            context.publish(Ok(Update::Settlement(settlement)));
        } else if marker == progress || marker == pause {
            let boundary = marker == progress
                && regs.rip == self.hourly as u64
                && regs.r14 == context.state as u64;
            let mode = context.mode();
            if boundary && mode.is_ok_and(|mode| mode.hour.rem_euclid(24) == 0) {
                self.daily.missed(context, false);
            }
            context.publish(mode.map(Update::Mode));
            return Ok(boundary && mode.is_ok());
        } else if marker == events[0].watch.address
            && let Some(charge) = self.charge.take()
        {
            self.charge = charge.hit(context, &regs, &mut events[0], self.daily.normal[0])?;
        } else {
            self.daily.hit(context, events, &regs, marker)?;
        }
        Ok(false)
    }

    fn control(&self, request: u32, signal: i32) -> io::Result<()> {
        // SAFETY: these control requests take a scalar signal number and no address.
        if unsafe { libc::ptrace(request as _, self.pid, 0_usize, signal as usize) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn stopped(&self) -> io::Result<Option<i32>> {
        let mut info = MaybeUninit::<libc::siginfo_t>::zeroed();
        let opts = libc::WSTOPPED | libc::WEXITED | libc::WNOWAIT | libc::WNOHANG | libc::__WALL;
        // SAFETY: the kernel writes one siginfo_t and leaves exit status to std::process::Child.
        if unsafe { libc::waitid(libc::P_PID, self.pid as _, info.as_mut_ptr(), opts) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: waitid either filled this zero-initialized record or indicated no change.
        let info = unsafe { info.assume_init() };
        match info.si_code {
            0 => Ok(None),
            libc::CLD_TRAPPED | libc::CLD_STOPPED => {
                let mut status = 0;
                // SAFETY: consume only the stop identified by waitid for this child.
                let pid = unsafe {
                    libc::waitpid(self.pid, &raw mut status, libc::__WALL | libc::WNOHANG)
                };
                if pid < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok((pid != 0).then_some(status))
            }
            _ => Ok(Some(0)),
        }
    }

    fn marker(&self) -> io::Result<Option<usize>> {
        let mut info = MaybeUninit::<libc::siginfo_t>::zeroed();
        // SAFETY: PTRACE_GETSIGINFO fills a siginfo_t while the child is stopped.
        if unsafe {
            libc::ptrace(
                libc::PTRACE_GETSIGINFO,
                self.pid,
                0_usize,
                info.as_mut_ptr(),
            )
        } < 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: on x86-64 si_perf_data follows the fault address at byte 24 of a TRAP_PERF record.
        unsafe {
            if info.assume_init_ref().si_code != TRAP_PERF {
                return Ok(None);
            }
            Ok(Some(info.as_ptr().cast::<usize>().add(3).read()))
        }
    }

    fn command(
        &self,
        context: &mut Context,
        regs: &libc::user_regs_struct,
    ) -> super::Result<Update> {
        if !context.executing()? {
            return context.executed();
        }
        let command = if regs.rip == self.batch as u64 && regs.r14 == context.session as u64 {
            context.game.pointer(regs.r15 as usize, regs.r12 as usize)?
        } else if regs.rip == self.immediate as u64 && regs.r12 == context.session as u64 {
            regs.r14 as usize
        } else {
            return Err("unexpected native command dispatch");
        };
        context.accept(command)
    }

    fn registers(&self) -> io::Result<libc::user_regs_struct> {
        let mut regs = MaybeUninit::<libc::user_regs_struct>::uninit();
        // SAFETY: GETREGS writes the architecture's complete register record on success.
        unsafe {
            if libc::ptrace(libc::PTRACE_GETREGS, self.pid, 0_usize, regs.as_mut_ptr()) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(regs.assume_init())
        }
    }
}

pub(super) fn run(
    mut context: Context,
    stop: &AtomicBool,
    initial: Mode,
    ready: &SyncSender<Option<u64>>,
) -> io::Result<()> {
    let mut child = Child::new(&context)?;
    child.control(libc::PTRACE_SEIZE, 0)?;
    child.control(libc::PTRACE_INTERRUPT, 0)?;
    let mut installed: Option<[Event; 4]> = None;
    let mut delivered = 0u64;
    let mut detaching = false;
    let mut stopping_at = None;
    let mut failure = None;
    let mut resumed: Option<Instant> = None;
    loop {
        if !detaching && stop.load(Ordering::Acquire) {
            detaching = true;
            child.control(libc::PTRACE_INTERRUPT, 0)?;
        }
        let status = match child.stopped() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
            Ok(None) => {
                if !detaching
                    && context.shared.verify.swap(false, Ordering::AcqRel)
                    && let Some(mode) = context.verify()
                    && let Some(events) = &installed
                {
                    let count = events.iter().map(Event::count).sum::<io::Result<u64>>()?;
                    if count == delivered {
                        context.publish(Ok(Update::Check(mode)));
                    }
                }
                if resumed.is_some_and(|at| at.elapsed() < POLL_INTERVAL) {
                    thread::yield_now();
                } else {
                    resumed = None;
                    thread::park_timeout(POLL_INTERVAL);
                }
                continue;
            }
            Ok(Some(status)) if !libc::WIFSTOPPED(status) => return Ok(()),
            Ok(Some(status)) => status,
        };
        let signal = libc::WSTOPSIG(status);
        let interrupt = status >> 16 == libc::PTRACE_EVENT_STOP;
        let hit = if !interrupt && signal == libc::SIGTRAP {
            child.marker()?.and_then(|cookie| {
                installed
                    .as_ref()?
                    .iter()
                    .find(|event| event.cookie == cookie)
                    .map(|event| event.watch.address)
            })
        } else {
            None
        };
        if let Some(marker) = hit
            && let Some(events) = installed.as_mut()
        {
            delivered += 1;
            if !detaching {
                match child.capture(&mut context, events, marker) {
                    Ok(true) => context.shared.hold_hour(false),
                    Ok(false) => {}
                    Err(_) if context.shared.campaign_ended.load(Ordering::Acquire) => {}
                    Err(error) => failure = Some(error),
                }
                detaching = failure.is_some() || stop.load(Ordering::Acquire);
            }
        }
        let forward = if interrupt || hit.is_some() {
            0
        } else {
            signal
        };
        if detaching {
            if stopping_at.is_none() {
                let mut total = 0;
                if let Some(events) = &installed {
                    for event in events {
                        event.disable()?;
                        total += event.count()?;
                    }
                }
                stopping_at = Some(total);
            }
            if stopping_at.is_some_and(|total| delivered < total) {
                child.control(libc::PTRACE_CONT, forward)?;
                continue;
            }
            if let Some(mode) = context.verify() {
                context.publish(Ok(Update::Check(mode)));
            }
            drop(installed);
            child.control(libc::PTRACE_DETACH, forward)?;
            return failure.map_or(Ok(()), Err);
        }
        if interrupt {
            if signal != libc::SIGTRAP {
                if installed.is_none() {
                    child.control(libc::PTRACE_DETACH, 0)?;
                    return Err(io::Error::other("native game suspended before observation"));
                }
                child.control(libc::PTRACE_LISTEN, 0)?;
                continue;
            }
            if installed.is_none() {
                if context.mode().is_ok_and(|mode| mode != initial)
                    || context.shared.campaign_ended.load(Ordering::Acquire)
                    || context
                        .game
                        .field::<u8>(context.state, super::super::TICK_BUSY)
                        .map_err(io::Error::other)?
                        != 0
                {
                    child.control(libc::PTRACE_DETACH, 0)?;
                    let _ = ready.send(None);
                    return Ok(());
                }
                if context.executing().map_err(io::Error::other)? {
                    child.control(libc::PTRACE_CONT, 0)?;
                    thread::park_timeout(POLL_INTERVAL);
                    child.control(libc::PTRACE_INTERRUPT, 0)?;
                    continue;
                }
                match child.arm(&mut context) {
                    Ok(events) => {
                        installed = Some(events);
                        let _ = ready.send(Some(context.epoch.elapsed().as_nanos() as u64));
                    }
                    Err(error) => {
                        child.control(libc::PTRACE_DETACH, 0)?;
                        return Err(error);
                    }
                }
            }
        }
        child.control(libc::PTRACE_CONT, forward)?;
        resumed = hit.map(|_| Instant::now());
    }
}
