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
from pathlib import Path

import scratch
import threads

GAME_LOCK = Path(tempfile.gettempdir()) / "claude" / "hoi4_game.lock"
STALE_LOCK_SECONDS = 90 * 60
CREATE_SUSPENDED = 0x4
WATCHED = ("replay-desktop.exe", "hoi4.exe", "recorder.exe", "viewer.exe")


class ProcessEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD), ("heap", c.c_size_t), ("module", w.DWORD),
                ("threads", w.DWORD), ("parent", w.DWORD), ("priority", w.LONG), ("flags", w.DWORD), ("exe", w.WCHAR * 260)]


class MemoryStatus(c.Structure):
    _fields_ = [("length", w.DWORD), ("load", w.DWORD)] + [(name, c.c_uint64) for name in (
        "total", "available", "total_file", "available_file", "total_virtual", "available_virtual", "extended")]


def kernel32():
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateToolhelp32Snapshot.restype = w.HANDLE
    k.Process32FirstW.argtypes = k.Process32NextW.argtypes = [w.HANDLE, c.POINTER(ProcessEntry)]
    k.GetSystemTimes.argtypes = [c.POINTER(c.c_uint64)] * 3
    k.GlobalMemoryStatusEx.argtypes = [c.POINTER(MemoryStatus)]
    k.CloseHandle.argtypes = [w.HANDLE]
    return k


def processes(k=None):
    """(pid, exe) of every running process whose image is one of WATCHED."""
    k = k or kernel32()
    snapshot = k.CreateToolhelp32Snapshot(2, 0)
    found = []
    try:
        entry = ProcessEntry(size=c.sizeof(ProcessEntry))
        more = k.Process32FirstW(snapshot, c.byref(entry))
        while more:
            if entry.exe.lower() in WATCHED:
                found.append((entry.pid, entry.exe.lower()))
            more = k.Process32NextW(snapshot, c.byref(entry))
    finally:
        k.CloseHandle(snapshot)
    return found


def cpu_percent(seconds=1.0, k=None):
    k = k or kernel32()

    def read():
        idle, kernel, user = (c.c_uint64() for _ in range(3))
        k.GetSystemTimes(c.byref(idle), c.byref(kernel), c.byref(user))
        return idle.value, kernel.value + user.value

    idle0, all0 = read()
    time.sleep(seconds)
    idle1, all1 = read()
    return round(100 * (1 - (idle1 - idle0) / max(1, all1 - all0)), 1)


def free_memory(k=None):
    k = k or kernel32()
    status = MemoryStatus(length=c.sizeof(MemoryStatus))
    k.GlobalMemoryStatusEx(c.byref(status))
    return status.available


def game_lock(now=None, path=GAME_LOCK):
    """None when no game session holds the lock, else its age in seconds and whether that age makes it stale."""
    if not path.exists():
        return None
    age = (now or time.time()) - path.stat().st_mtime
    return {"path": str(path), "ageSeconds": round(age), "stale": age > STALE_LOCK_SECONDS}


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
    others = [{"pid": pid, "exe": exe} for pid, exe in processes(k) if pid not in set(own)]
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

    def __init__(self):
        self.k = c.WinDLL("kernel32", use_last_error=True)
        self.k.CreateJobObjectW.restype = w.HANDLE
        self.k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
        self.k.TerminateJobObject.argtypes = [w.HANDLE, w.UINT]
        self.k.QueryInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.c_void_p]
        self.handle = self.k.CreateJobObjectW(None, None)
        if not self.handle:
            raise c.WinError(c.get_last_error())

    def start(self, command, **options):
        """Starts `command` suspended, puts it in this Job, then lets it run, so everything it starts is inside."""
        process = subprocess.Popen(command, creationflags=CREATE_SUSPENDED, **options)
        try:
            if not self.k.AssignProcessToJobObject(self.handle, int(process._handle)):
                raise c.WinError(c.get_last_error())
            if c.WinDLL("ntdll").NtResumeProcess(w.HANDLE(int(process._handle))):
                raise OSError(f"could not resume process {process.pid}")
        except BaseException:
            process.kill()
            process.wait()
            raise
        return process

    def active(self):
        accounting = threads.Accounting()
        if not self.k.QueryInformationJobObject(self.handle, 1, c.byref(accounting), c.sizeof(accounting), None):
            raise c.WinError(c.get_last_error())
        return accounting.active

    def terminate(self):
        self.k.TerminateJobObject(self.handle, 1)

    def wait_empty(self, seconds):
        """Waits for every process in the Job to have ended; False when some still run after `seconds`."""
        deadline = time.monotonic() + seconds
        while self.active():
            if time.monotonic() >= deadline:
                return False
            time.sleep(0.25)
        return True

    def close(self):
        self.k.CloseHandle(self.handle)
