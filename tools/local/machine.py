"""The machine's state around a local run: CPU load, other BattlePlan apps and games running, the shared game lock,
free disk and memory, and an optional slot marker to wait for. A run is never refused for load: the load is recorded
beside it. It is refused only for what would corrupt it or the machine (too little disk)."""

import ctypes as c
import os
import tempfile
import time
from ctypes import wintypes as w
from pathlib import Path

import scratch

GAME_LOCK = Path(tempfile.gettempdir()) / "claude" / "hoi4_game.lock"
STALE_LOCK_SECONDS = 90 * 60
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


def take_game_lock(path=GAME_LOCK):
    """Creates the shared game lock folder; refuses while a fresh one exists."""
    held = game_lock(path=path)
    if held and not held["stale"]:
        raise RuntimeError(f"another agent holds the game lock ({held['ageSeconds']} s old): {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    if held:
        path.rmdir()
    path.mkdir()
    return path


def release_game_lock(path=GAME_LOCK):
    if path.is_dir():
        path.rmdir()
