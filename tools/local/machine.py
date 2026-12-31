"""The machine's state around a local run: CPU load, other BattlePlan apps and games running, the shared game lock,
free disk and memory, and an optional slot marker to wait for. A run is never refused for load: the load is recorded
beside it. It is refused only for what would corrupt it or the machine (too little disk)."""

import ctypes as c
import os
import subprocess
import tempfile
import threading
import time
import uuid
from ctypes import wintypes as w
from functools import cache
from pathlib import Path

import scratch

GAME_LOCK = Path(tempfile.gettempdir()) / "claude" / "hoi4_game.lock"
STALE_LOCK_SECONDS = 90 * 60
NO_MORE_FILES = 18
CREATE_SUSPENDED = 0x4
WATCHED = ("battleplan.exe", "battleplan-recorder.exe", "hoi4.exe", "battleplan-cli.exe", "viewer.exe")


def checked(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


class ProcessEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD), ("heap", c.c_size_t), ("module", w.DWORD),
                ("threads", w.DWORD), ("parent", w.DWORD), ("priority", w.LONG), ("flags", w.DWORD), ("exe", w.WCHAR * 260)]


class MemoryStatus(c.Structure):
    _fields_ = [("length", w.DWORD), ("load", w.DWORD)] + [(name, c.c_uint64) for name in (
        "total", "available", "total_file", "available_file", "total_virtual", "available_virtual", "extended")]


class JobLimits(c.Structure):
    _fields_ = [("process_time", c.c_int64), ("job_time", c.c_int64), ("flags", w.DWORD),
                ("min_ws", c.c_size_t), ("max_ws", c.c_size_t), ("active_limit", w.DWORD),
                ("affinity", c.c_size_t), ("priority", w.DWORD), ("scheduling", w.DWORD)]


class ExtendedJobLimits(c.Structure):
    _fields_ = [("basic", JobLimits), ("io", c.c_uint64 * 6), ("process_memory", c.c_size_t),
                ("job_memory", c.c_size_t), ("peak_process", c.c_size_t), ("peak_job", c.c_size_t)]


class Accounting(c.Structure):
    _fields_ = [("user", c.c_int64), ("kernel", c.c_int64), ("this_user", c.c_int64), ("this_kernel", c.c_int64),
                ("faults", w.DWORD), ("processes", w.DWORD), ("active", w.DWORD), ("terminated", w.DWORD)]


@cache
def process_id_list(limit):
    class ProcessIds(c.Structure):
        _fields_ = [("assigned", w.DWORD), ("listed", w.DWORD), ("pids", c.c_size_t * limit)]
    return ProcessIds


class Startup(c.Structure):
    _fields_ = [("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR),
                ("x", w.DWORD), ("y", w.DWORD), ("width", w.DWORD), ("height", w.DWORD), ("xchars", w.DWORD),
                ("ychars", w.DWORD), ("fill", w.DWORD), ("flags", w.DWORD), ("show", w.WORD),
                ("reserved2size", w.WORD), ("reserved2", c.c_void_p), ("stdin", w.HANDLE), ("stdout", w.HANDLE),
                ("stderr", w.HANDLE)]


class ProcessInfo(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


class ProcessMemory(c.Structure):
    _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [(name, c.c_size_t) for name in (
        "peak_working_set", "working_set", "peak_paged_pool", "paged_pool", "peak_nonpaged_pool", "nonpaged_pool",
        "pagefile", "peak_pagefile", "private")]


def kernel32():
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.DWORD]
    k.CreateToolhelp32Snapshot.restype = w.HANDLE
    k.Process32FirstW.argtypes = k.Process32NextW.argtypes = [w.HANDLE, c.POINTER(ProcessEntry)]
    k.GetSystemTimes.argtypes = [c.POINTER(c.c_uint64)] * 3
    k.GlobalMemoryStatusEx.argtypes = [c.POINTER(MemoryStatus)]
    k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.OpenProcess.restype = k.GetCurrentProcess.restype = w.HANDLE
    k.GetProcessTimes.argtypes = [w.HANDLE] + [c.POINTER(c.c_uint64)] * 4
    k.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
    k.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
    k.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
    k.GetProcessAffinityMask.argtypes = [w.HANDLE, c.POINTER(c.c_size_t), c.POINTER(c.c_size_t)]
    k.SetProcessAffinityMask.argtypes = [w.HANDLE, c.c_size_t]
    k.CreateJobObjectW.argtypes = [c.c_void_p, w.LPCWSTR]
    k.CreateJobObjectW.restype = w.HANDLE
    k.SetInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD]
    k.QueryInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.c_void_p]
    k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
    k.TerminateJobObject.argtypes = [w.HANDLE, w.UINT]
    k.CreateProcessW.argtypes = [w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL, w.DWORD, c.c_void_p, w.LPCWSTR,
                                 c.POINTER(Startup), c.POINTER(ProcessInfo)]
    k.ResumeThread.argtypes = [w.HANDLE]
    k.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
    k.CloseHandle.argtypes = [w.HANDLE]
    return k


def process_api():
    api = c.WinDLL("psapi", use_last_error=True)
    api.EnumProcesses.argtypes = [c.POINTER(w.DWORD), w.DWORD, c.POINTER(w.DWORD)]
    api.GetProcessMemoryInfo.argtypes = [w.HANDLE, c.POINTER(ProcessMemory), w.DWORD]
    return api


def processes(k=None):
    """The watched programs that run, by number and name, or None when Windows didn't tell all of them."""
    k = k or kernel32()
    snapshot = k.CreateToolhelp32Snapshot(2, 0)
    if snapshot in (None, w.HANDLE(-1).value):
        return None
    found = []
    try:
        entry = ProcessEntry(size=c.sizeof(ProcessEntry))
        more = k.Process32FirstW(snapshot, c.byref(entry))
        while more:
            if entry.exe.lower() in WATCHED:
                found.append((entry.pid, entry.exe.lower()))
            more = k.Process32NextW(snapshot, c.byref(entry))
        if c.get_last_error() != NO_MORE_FILES:
            return None
    finally:
        k.CloseHandle(snapshot)
    return found


def process_times(k, handle):
    made, ended, kernel, user = (c.c_uint64() for _ in range(4))
    if k.GetProcessTimes(handle, c.byref(made), c.byref(ended), c.byref(kernel), c.byref(user)):
        return made.value, kernel.value + user.value
    return None


def process_image(k, handle):
    name, size = c.create_unicode_buffer(1024), w.DWORD(1024)
    if k.QueryFullProcessImageNameW(handle, 0, name, c.byref(size)):
        return Path(name.value).name
    return None


def process_counters(k, api):
    pids, used = (w.DWORD * 8192)(), w.DWORD()
    api.EnumProcesses(pids, c.sizeof(pids), c.byref(used))
    found = {}
    for pid in pids[:used.value // c.sizeof(w.DWORD)]:
        handle = k.OpenProcess(0x1000, False, pid)
        if not handle:
            continue
        try:
            times = process_times(k, handle)
            if times is not None:
                found[pid] = (times[1], process_image(k, handle) or str(pid))
        finally:
            k.CloseHandle(handle)
    return found


def system_times(k, *, strict=True):
    idle, kernel, user = (c.c_uint64() for _ in range(3))
    ok = k.GetSystemTimes(c.byref(idle), c.byref(kernel), c.byref(user))
    if strict:
        checked(ok)
    return idle.value, kernel.value + user.value


def cpu_load(seconds, k, *, api=None, strict=True):
    idle0, all0 = system_times(k, strict=strict)
    before = process_counters(k, api) if api is not None else {}
    time.sleep(seconds)
    idle1, all1 = system_times(k, strict=strict)
    after = process_counters(k, api) if api is not None else {}
    total = all1 - all0
    busy = [{"name": name, "pid": pid, "cpu": 100.0 * (ticks - before[pid][0]) / max(1, total)}
            for pid, (ticks, name) in after.items() if pid in before and before[pid][1] == name]
    busy.sort(key=lambda entry: -entry["cpu"])
    return idle1 - idle0, total, busy


def cpu_percent(seconds=1.0, k=None):
    idle, total, _ = cpu_load(seconds, k or kernel32(), strict=False)
    return round(100 * (1 - idle / max(1, total)), 1)


def memory_status(k, *, strict=True):
    status = MemoryStatus(length=c.sizeof(MemoryStatus))
    ok = k.GlobalMemoryStatusEx(c.byref(status))
    if strict:
        checked(ok)
    return status


def free_memory(k=None):
    return memory_status(k or kernel32(), strict=False).available


def private_bytes(pid, k=None):
    """The memory that only this process has: [now, the most so far]. A block on the graphics card counts as well where the program can write to it."""
    k, api = k or kernel32(), process_api()
    process = checked(k.OpenProcess(0x1000, False, pid))
    try:
        found = ProcessMemory(cb=c.sizeof(ProcessMemory))
        checked(api.GetProcessMemoryInfo(process, c.byref(found), found.cb))
        return [found.private, found.peak_pagefile]
    finally:
        k.CloseHandle(process)


def job_accounting(k, job, *, strict=True):
    accounting = Accounting()
    ok = k.QueryInformationJobObject(job, 1, c.byref(accounting), c.sizeof(accounting), None)
    if strict:
        checked(ok)
    return accounting if ok else None


def job_pids(k, job, limit=4096):
    listed = process_id_list(limit)()
    checked(k.QueryInformationJobObject(job, 3, c.byref(listed), c.sizeof(listed), None))
    return listed.pids[:listed.listed]


def start_process(command, *, affinity=None, k=None, **options):
    process = subprocess.Popen(command, **options)
    if affinity:
        k = k or kernel32()
        if not k.SetProcessAffinityMask(int(process._handle), affinity):
            error = c.WinError(c.get_last_error())
            process.kill()
            process.wait()
            raise error
    return process


def wait_process(process, seconds):
    try:
        process.wait(timeout=seconds)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        return False
    return True


def game_lock(now=None, path=GAME_LOCK):
    """None when no game session holds the lock, else its age in seconds and whether that age makes it stale."""
    if not path.exists():
        return None
    age = (now or time.time()) - path.stat().st_mtime
    return {"path": str(path), "ageSeconds": round(age), "stale": age > STALE_LOCK_SECONDS}


def is_alive(pid, k=None):
    """Whether a process has this number. One that may not be asked lives too."""
    k = k or kernel32()
    handle = k.OpenProcess(0x00100000, False, pid)
    if not handle:
        return c.get_last_error() != 87
    try:
        return k.WaitForSingleObject(handle, 0) != 0
    finally:
        k.CloseHandle(handle)


def remove_left_lock(path=GAME_LOCK, alive=is_alive, running=processes):
    """Removes the game lock of a run that was ended from outside: its owner's process is gone and no game runs. True when
    it did. Whatever can't be told leaves the lock where it is. One at a time from the first look to the removal, so what is
    removed is what was looked at. The owner first and the games behind it: one that is gone starts no game any more."""
    if os.name != "nt":
        return False
    import msvcrt
    try:
        turn = open(path.with_name(path.name + ".removing"), "a")
    except OSError:
        return False
    with turn:
        try:
            msvcrt.locking(turn.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            return False
        try:
            pid = int((path / "owner").read_text(encoding="utf-8").partition("-")[0])
            if alive(pid):
                return False
            games = running()
            if games is None or any(exe == "hoi4.exe" for _, exe in games):
                return False
            (path / "owner").unlink()
            path.rmdir()
            return True
        except (OSError, ValueError):
            return False
        finally:
            turn.seek(0)
            msvcrt.locking(turn.fileno(), msvcrt.LK_UNLCK, 1)


def wait_for(marker, timeout_seconds):
    """Waits for another agent's slot marker file to exist; True when it appeared, False when the wait ran out."""
    marker = Path(marker)
    deadline = time.monotonic() + timeout_seconds
    while not marker.exists():
        if time.monotonic() >= deadline:
            return False
        time.sleep(5)
    return True


def state(folder, own=(), seconds=1.0):
    """The machine now: CPU load over `seconds`, watched processes not in `own`, the game lock, free disk and memory."""
    k = kernel32()
    others = [{"pid": pid, "exe": exe} for pid, exe in (processes(k) or ()) if pid not in set(own)]
    return {"at": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "cpuPercent": cpu_percent(seconds, k), "logicalCpus": os.cpu_count(),
            "others": others, "gameLock": game_lock(), "freeDiskGiB": round(scratch.free(folder) / 2 ** 30, 1),
            "freeMemoryGiB": round(free_memory(k) / 2 ** 30, 1)}


class GameLock:
    """The shared game lock, held by this run: a folder with an owner token, its time refreshed while held so it never
    looks stale to another agent, and removed on release only while the token is still this run's and nothing the run
    started is left alive (`keep`)."""

    def __init__(self, path=GAME_LOCK, refresh_seconds=60):
        self.path, self.refresh = path, refresh_seconds
        self.token = f"{os.getpid()}-{uuid.uuid4().hex}"
        self.keep = False
        self.done = threading.Event()
        self.beat = threading.Thread(target=self.heartbeat, name="game lock heartbeat", daemon=True)

    def __enter__(self):
        held = game_lock(path=self.path)
        if held and not held["stale"]:
            raise RuntimeError(f"another agent holds the game lock ({held['ageSeconds']} s old): {self.path}")
        self.path.parent.mkdir(parents=True, exist_ok=True)
        if held:
            raise RuntimeError(f"a stale game lock ({held['ageSeconds']} s old) is in the way: check no game runs, then remove {self.path}")
        self.path.mkdir()
        (self.path / "owner").write_text(self.token, encoding="utf-8")
        self.beat.start()
        return self

    def owned(self):
        try:
            return (self.path / "owner").read_text(encoding="utf-8") == self.token
        except OSError:
            return False

    def heartbeat(self):
        while not self.done.wait(self.refresh):
            if self.owned():
                os.utime(self.path)

    def __exit__(self, *_):
        self.done.set()
        self.beat.join()
        if self.owned() and not self.keep:
            (self.path / "owner").unlink()
            self.path.rmdir()


class OwnedJob:
    """A Job object holding the processes one command started, so a timeout stops that tree and nothing else."""

    def __init__(self, k=None):
        self.k = k or kernel32()
        self.handle = checked(self.k.CreateJobObjectW(None, None))

    def configure(self, *, affinity, priority, kill_on_close, memory=0, job_memory=0, processes=0):
        """`priority`: the class that all of its processes keep, 0 for none. Under one Windows says yes to `SetThreadPriority` and does nothing, so a program that puts one of its threads first has to be measured without.
        `memory`: the bytes that one of its processes may commit, `job_memory`: all of them together. Whoever asks for more is refused by Windows, and only that process ends.
        `processes`: how many of them may run at once. Whoever begins one more is refused by Windows."""
        limits = ExtendedJobLimits(process_memory=memory)
        limits.basic.flags = (0x2000 if kill_on_close else 0) | (0x20 if priority else 0) | (0x10 if affinity else 0) | (0x100 if memory else 0)
        limits.basic.priority = priority
        limits.basic.affinity = affinity or 0
        if job_memory:
            limits.basic.flags |= 0x200
            limits.job_memory = job_memory
        if processes:
            limits.basic.flags |= 0x8
            limits.basic.active_limit = processes
        checked(self.k.SetInformationJobObject(self.handle, 9, c.byref(limits), c.sizeof(limits)))

    def assign(self, process_handle):
        checked(self.k.AssignProcessToJobObject(self.handle, process_handle))

    def start(self, command, **options):
        """Starts `command` suspended, puts it in this Job, then lets it run, so everything it starts is inside."""
        process = subprocess.Popen(command, creationflags=CREATE_SUSPENDED, **options)
        try:
            self.assign(int(process._handle))
            if c.WinDLL("ntdll").NtResumeProcess(w.HANDLE(int(process._handle))):
                raise OSError(f"could not resume process {process.pid}")
        except BaseException:
            process.kill()
            process.wait()
            raise
        return process

    def start_on_desktop(self, exe, args, environment, log, desktop_name):
        import msvcrt

        with open(os.devnull, "rb") as null:
            out, inp = (msvcrt.get_osfhandle(stream.fileno()) for stream in (log, null))
            for handle in (out, inp):
                os.set_handle_inheritable(handle, True)
            startup = Startup(cb=c.sizeof(Startup), desktop="winsta0\\" + desktop_name,
                              flags=0x100, stdout=out, stderr=out, stdin=inp)
            block = "".join(f"{key}={value}\0" for key, value in environment.items()) + "\0"
            info = ProcessInfo()
            command = c.create_unicode_buffer(subprocess.list2cmdline([str(exe), *args]))
            checked(self.k.CreateProcessW(str(exe), command, None, None, True, 0x08000400 | CREATE_SUSPENDED,
                                          (c.c_wchar * len(block))(*block), str(exe.parent), c.byref(startup), c.byref(info)))
            try:
                self.assign(info.process)
                if self.k.ResumeThread(info.thread) == 0xFFFFFFFF:
                    raise c.WinError(c.get_last_error())
            except BaseException:
                self.k.TerminateProcess(info.process, 1)
                self.k.CloseHandle(info.thread)
                self.k.CloseHandle(info.process)
                raise
        return info

    def usage(self):
        basic, limits = job_accounting(self.k, self.handle), ExtendedJobLimits()
        checked(self.k.QueryInformationJobObject(self.handle, 9, c.byref(limits), c.sizeof(limits), None))
        return (basic.user + basic.kernel) / 1e7, limits.peak_job

    def active(self):
        return job_accounting(self.k, self.handle).active

    def terminate(self):
        self.k.TerminateJobObject(self.handle, 1)

    def wait_empty(self, seconds):
        """Waits for every process in the Job to have ended; False when some still run after `seconds`."""
        deadline = time.monotonic() + seconds
        while self.active():
            if time.monotonic() >= deadline:
                return False
            time.sleep(0.01)
        return True

    def close(self):
        self.k.CloseHandle(self.handle)
