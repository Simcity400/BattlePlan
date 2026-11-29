"""Thread CPU of a measured app: every thread of the processes in its Job object (or of one process), sampled with
GetThreadTimes in the background, and the machine's busy time beside it. Chromium's CPU throttler thread spins to
slow the page; it is its own figure, outside "webview". `summarise` turns two samples into CPU
milliseconds by thread name, the load outside the app's Job, and what the sampler itself cost.

A sample is {"at": epoch ms, "capacity": all processors' 100 ns, "idle": 100 ns, "job": the Job's 100 ns or None,
"threads": {"pid:tid": 100 ns}, "sampler": the sampling thread's own CPU ms}. Thread handles stay open, so a thread
that exits in the window keeps its final count, and a thread born in it counts from zero."""

import ctypes as c
import threading
import time
from ctypes import wintypes as w
from pathlib import Path

TICKS_PER_MS = 10_000
EPOCH_OFFSET_MS = 11_644_473_600_000
LOADED_PERCENT = 50.0
THROTTLER = "CPUThrottlingThread"
HEADLINE = {
    "rendererMain": lambda info: info["name"] == "CrRendererMain",
    "workers": lambda info: info["name"].startswith("DedicatedWorker"),
    "webview": lambda info: info["exe"] == "msedgewebview2.exe" and info["name"] != THROTTLER,
    "throttler": lambda info: info["name"] == THROTTLER,
    "app": lambda info: info["exe"] == "replay-desktop.exe",
    "viewer": lambda info: info["exe"] == "viewer.exe",
}


def family(name):
    """A thread's name without its trailing number: `map worker 3` is `map worker`."""
    return name.rstrip("0123456789 #-").strip() or name


def group(info):
    return f"{info['exe']}: {family(info['name'])}"


def delta(first, last, key, info):
    """CPU 100 ns a thread used between two samples; a thread first seen after `first` counts from zero when it was
    born inside the window, and is left out (None) when it was not."""
    if key not in last["threads"]:
        return None
    if key in first["threads"]:
        return last["threads"][key] - first["threads"][key]
    return last["threads"][key] if info.get("bornMs") is not None and info["bornMs"] >= first["at"] else None


def nearest(samples, at, before):
    candidates = [sample for sample in samples if (sample["at"] <= at if before else sample["at"] >= at)]
    if not candidates:
        return samples[0] if before else samples[-1]
    return candidates[-1] if before else candidates[0]


def summarise(samples, infos, start, end):
    """CPU ms by thread group and headline figure, and the load, between the samples bracketing [start, end]."""
    if len(samples) < 2:
        raise ValueError("the sampler took fewer than two samples")
    first, last = nearest(samples, start, True), nearest(samples, end, False)
    seconds = (last["at"] - first["at"]) / 1000
    if seconds <= 0:
        raise ValueError("the measured window holds no time between samples")
    groups, headline, unknown = {}, {name: 0.0 for name in HEADLINE}, 0
    for key, info in infos.items():
        used = delta(first, last, key, info)
        if used is None:
            unknown += key in last["threads"]
            continue
        ms = used / TICKS_PER_MS
        entry = groups.setdefault(group(info), {"ms": 0.0, "threads": 0})
        entry["ms"] += ms
        entry["threads"] += 1
        for name, matches in HEADLINE.items():
            if matches(info):
                headline[name] += ms
    capacity = last["capacity"] - first["capacity"]
    busy = capacity - (last["idle"] - first["idle"])
    job = None if first.get("job") is None or last.get("job") is None else last["job"] - first["job"]
    return {
        "seconds": round(seconds, 3),
        "ms": {name: round(value, 3) for name, value in headline.items()},
        "totalMs": round(sum(entry["ms"] for entry in groups.values()), 3),
        "groups": {name: {"ms": round(entry["ms"], 3), "threads": entry["threads"]}
                   for name, entry in sorted(groups.items(), key=lambda item: -item[1]["ms"])},
        "threadsLeftOut": unknown,
        "systemPercent": round(100 * busy / capacity, 1) if capacity > 0 else None,
        "outsidePercent": round(100 * (busy - job) / capacity, 1) if capacity > 0 and job is not None else None,
        "samplerMsPerSecond": round((last["sampler"] - first["sampler"]) / seconds, 2),
    }


def per_unit(ms, units):
    """Each headline figure's CPU ms per unit; a unit count of zero or None leaves the figure unrecorded."""
    return {name: (round(value / units, 4) if units else None) for name, value in ms.items()}


class Accounting(c.Structure):
    _fields_ = [("user", c.c_int64), ("kernel", c.c_int64), ("this_user", c.c_int64), ("this_kernel", c.c_int64),
                ("faults", w.DWORD), ("processes", w.DWORD), ("active", w.DWORD), ("terminated", w.DWORD)]


class ProcessIds(c.Structure):
    _fields_ = [("assigned", w.DWORD), ("listed", w.DWORD), ("pids", c.c_size_t * 4096)]


class ThreadEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("tid", w.DWORD), ("pid", w.DWORD),
                ("base", w.LONG), ("delta", w.LONG), ("flags", w.DWORD)]


def kernel32():
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateToolhelp32Snapshot.restype = w.HANDLE
    k.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.DWORD]
    k.Thread32First.argtypes = k.Thread32Next.argtypes = [w.HANDLE, c.POINTER(ThreadEntry)]
    k.OpenThread.restype = k.OpenProcess.restype = w.HANDLE
    k.OpenThread.argtypes = k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.GetThreadTimes.argtypes = [w.HANDLE] + [c.POINTER(c.c_uint64)] * 4
    k.GetSystemTimes.argtypes = [c.POINTER(c.c_uint64)] * 3
    k.GetThreadDescription.argtypes = [w.HANDLE, c.POINTER(c.c_wchar_p)]
    k.GetThreadDescription.restype = c.c_long
    k.QueryInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.c_void_p]
    k.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
    k.GetCurrentThread.restype = w.HANDLE
    k.CloseHandle.argtypes = [w.HANDLE]
    k.LocalFree.argtypes = [c.c_void_p]
    return k


class Sampler:
    """Samples every `interval` seconds until `stop()`. Give it a Job handle (the suite's App.job) or a fixed set of
    process ids; it opens only threads of those processes, for query, and never signals or stops anything."""

    def __init__(self, job=None, pids=None, interval=0.2, refresh=0.75):
        if (job is None) == (pids is None):
            raise ValueError("sample a Job or a set of process ids")
        self.k = kernel32()
        self.job, self.fixed, self.interval, self.refresh = job, set(pids or ()), interval, refresh
        self.handles, self.infos, self.exes, self.samples, self.errors = {}, {}, {}, [], []
        self.done = threading.Event()
        self.worker = threading.Thread(target=self.loop, name="local thread sampler", daemon=True)
        self.seen = 0.0

    def __enter__(self):
        self.worker.start()
        return self

    def __exit__(self, *_):
        self.stop()

    def stop(self):
        if not self.done.is_set():
            self.done.set()
            self.worker.join()
            for handle in self.handles.values():
                self.k.CloseHandle(handle)

    def pids(self):
        if self.job is None:
            return self.fixed
        listed = ProcessIds()
        if not self.k.QueryInformationJobObject(self.job, 3, c.byref(listed), c.sizeof(listed), None):
            raise c.WinError(c.get_last_error())
        return {int(pid) for pid in listed.pids[:listed.listed]}

    def exe(self, pid):
        if pid not in self.exes:
            handle = self.k.OpenProcess(0x1000, False, pid)
            name = None
            if handle:
                buffer, size = c.create_unicode_buffer(1024), w.DWORD(1024)
                if self.k.QueryFullProcessImageNameW(handle, 0, buffer, c.byref(size)):
                    name = Path(buffer.value).name.lower()
                self.k.CloseHandle(handle)
            self.exes[pid] = name or str(pid)
        return self.exes[pid]

    def times(self, handle):
        made, ended, kernel, user = (c.c_uint64() for _ in range(4))
        if self.k.GetThreadTimes(handle, c.byref(made), c.byref(ended), c.byref(kernel), c.byref(user)):
            return made.value, kernel.value + user.value
        return None

    def name(self, handle):
        text = c.c_wchar_p()
        if self.k.GetThreadDescription(handle, c.byref(text)) >= 0 and text.value:
            found = text.value
            self.k.LocalFree(text)
            return found
        return "(unnamed)"

    def discover(self):
        pids = self.pids()
        snapshot = self.k.CreateToolhelp32Snapshot(4, 0)
        if snapshot in (None, w.HANDLE(-1).value):
            raise c.WinError(c.get_last_error())
        try:
            entry = ThreadEntry(size=c.sizeof(ThreadEntry))
            more = self.k.Thread32First(snapshot, c.byref(entry))
            while more:
                key = f"{entry.pid}:{entry.tid}"
                if entry.pid in pids and key not in self.handles:
                    handle = self.k.OpenThread(0x0800, False, entry.tid)
                    measured = handle and self.times(handle)
                    if measured:
                        self.handles[key] = handle
                        self.infos[key] = {"exe": self.exe(entry.pid), "name": self.name(handle),
                                           "bornMs": measured[0] / TICKS_PER_MS - EPOCH_OFFSET_MS}
                    elif handle:
                        self.k.CloseHandle(handle)
                more = self.k.Thread32Next(snapshot, c.byref(entry))
        finally:
            self.k.CloseHandle(snapshot)

    def sample(self):
        if time.monotonic() - self.seen >= self.refresh:
            self.discover()
            self.seen = time.monotonic()
        idle, kernel, user = (c.c_uint64() for _ in range(3))
        self.k.GetSystemTimes(c.byref(idle), c.byref(kernel), c.byref(user))
        job = None
        if self.job is not None:
            accounting = Accounting()
            if self.k.QueryInformationJobObject(self.job, 1, c.byref(accounting), c.sizeof(accounting), None):
                job = accounting.user + accounting.kernel
        threads = {}
        for key, handle in self.handles.items():
            measured = self.times(handle)
            if measured:
                threads[key] = measured[1]
        own = self.times(self.k.GetCurrentThread())
        return {"at": time.time_ns() / 1e6, "capacity": kernel.value + user.value, "idle": idle.value, "job": job,
                "threads": threads, "sampler": own[1] / TICKS_PER_MS if own else 0.0}

    def loop(self):
        while True:
            try:
                self.samples.append(self.sample())
            except OSError as error:
                self.errors.append(str(error))
            if self.done.wait(self.interval):
                try:
                    self.samples.append(self.sample())
                except OSError as error:
                    self.errors.append(str(error))
                return
