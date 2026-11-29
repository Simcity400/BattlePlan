"""Thread CPU of a measured app: every thread of the processes in its Job object (or of one process), sampled with
GetThreadTimes in the background, and the machine's busy time beside it. Chromium's CPU throttler thread spins to
slow the page; it is its own figure, outside "webview". `summarise` turns two samples into CPU
milliseconds by thread name over an exact window, the load outside the app's Job, and what the sampler itself cost.

A sample is {"at": epoch ms, "capacity": all processors' 100 ns, "idle": 100 ns, "job": the Job's 100 ns or None,
"threads": {"pid:tid": 100 ns}, "sampler": the sampling thread's own CPU ms}. Thread handles stay open, so a thread
that exits in the window keeps its final count, and a thread born in it counts from zero."""

import ctypes as c
import threading
import time
from ctypes import wintypes as w

import machine

TICKS_PER_MS = 10_000
EPOCH_OFFSET_MS = 11_644_473_600_000
LOADED_PERCENT = 50.0
THROTTLER = "CPUThrottlingThread"
UNNAMED = "(unnamed)"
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


def bracket(samples, at):
    """The samples on either side of `at`; ValueError when the sampler did not cover it."""
    before = [sample for sample in samples if sample["at"] <= at]
    after = [sample for sample in samples if sample["at"] >= at]
    if not before or not after:
        raise ValueError(f"the sampler did not cover {at:.0f} (samples {samples[0]['at']:.0f} to {samples[-1]['at']:.0f})")
    return before[-1], after[0]


def interpolate(pair, at, read, born=None):
    """A cumulative counter's value at `at`, linear between the bracketing samples, or from zero at `born` when the
    thread was born between them; None when either sample lacks it."""
    low, high = pair
    if born is not None and low["at"] <= born <= high["at"]:
        if at <= born:
            return 0
        low = {**low, "at": born, "threads": {}}
    a, b = read(low), read(high)
    if a is None or b is None:
        return None
    if high["at"] == low["at"]:
        return a
    return a + (b - a) * (at - low["at"]) / (high["at"] - low["at"])


def thread_value(key, info):
    """Reads a thread's CPU from a sample: zero before it was born, None where the sampler did not have it."""
    def read(sample):
        if key in sample["threads"]:
            return sample["threads"][key]
        return 0 if info.get("bornMs") is not None and info["bornMs"] >= sample["at"] else None
    return read


def summarise(samples, infos, start, end):
    """CPU ms by thread group and headline figure, and the load, over exactly [start, end] (epoch ms): every counter
    is interpolated to both ends between the samples around them. A headline any of whose threads could not be read at
    both ends is None, never a partial sum."""
    if len(samples) < 2:
        raise ValueError("the sampler took fewer than two samples")
    if end <= start:
        raise ValueError("the measured window is empty")
    low, high = bracket(samples, start), bracket(samples, end)
    seconds = (end - start) / 1000
    groups, left_out = {}, 0
    headline = {name: 0.0 for name in HEADLINE}
    incomplete = set()
    for key, info in infos.items():
        read = thread_value(key, info)
        born = info.get("bornMs")
        begun, ended = interpolate(low, start, read, born), interpolate(high, end, read, born)
        matched = [name for name, matches in HEADLINE.items() if matches(info)]
        if begun is None or ended is None:
            left_out += 1
            incomplete.update(matched)
            continue
        ms = (ended - begun) / TICKS_PER_MS
        entry = groups.setdefault(group(info), {"ms": 0.0, "threads": 0})
        entry["ms"] += ms
        entry["threads"] += 1
        for name in matched:
            headline[name] += ms
    measured = {name for name in HEADLINE if any(HEADLINE[name](infos[key]) for key in infos)} - incomplete
    span = lambda field: interpolate(high, end, lambda sample: sample.get(field)) - interpolate(low, start, lambda sample: sample.get(field))
    capacity, busy = span("capacity"), span("capacity") - span("idle")
    job = None if any(sample.get("job") is None for sample in (*low, *high)) else span("job")
    return {
        "seconds": round(seconds, 3),
        "ms": {name: round(value, 3) if name in measured else None for name, value in headline.items()},
        "totalMs": round(sum(entry["ms"] for entry in groups.values()), 3),
        "groups": {name: {"ms": round(entry["ms"], 3), "threads": entry["threads"]}
                   for name, entry in sorted(groups.items(), key=lambda item: -item[1]["ms"])},
        "threadsLeftOut": left_out,
        "systemPercent": round(100 * busy / capacity, 1) if capacity > 0 else None,
        "outsidePercent": round(100 * (busy - job) / capacity, 1) if capacity > 0 and job is not None else None,
        "samplerMsPerSecond": round(span("sampler") / seconds, 2),
    }


def per_unit(ms, units):
    """Each headline figure's CPU ms per unit; an unrecorded figure, or a unit count of zero or None, stays unrecorded."""
    return {name: (round(value / units, 4) if units and value is not None else None) for name, value in ms.items()}


class ThreadEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("tid", w.DWORD), ("pid", w.DWORD),
                ("base", w.LONG), ("delta", w.LONG), ("flags", w.DWORD)]


def kernel32():
    k = machine.kernel32()
    k.Thread32First.argtypes = k.Thread32Next.argtypes = [w.HANDLE, c.POINTER(ThreadEntry)]
    k.OpenThread.restype = w.HANDLE
    k.OpenThread.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.GetThreadTimes.argtypes = [w.HANDLE] + [c.POINTER(c.c_uint64)] * 4
    k.GetThreadDescription.argtypes = [w.HANDLE, c.POINTER(c.c_wchar_p)]
    k.GetThreadDescription.restype = c.c_long
    k.GetCurrentThread.restype = w.HANDLE
    k.LocalFree.argtypes = [c.c_void_p]
    return k


class ThreadCounters:
    def __init__(self):
        self.k = kernel32()
        self.handles = {}
        self.ticks = tuple(c.c_uint64() for _ in range(4))
        self.refs = tuple(c.byref(value) for value in self.ticks)

    def close(self):
        for handle in self.handles.values():
            self.k.CloseHandle(handle)

    def discover(self, pids, on_open=None):
        snapshot = self.k.CreateToolhelp32Snapshot(4, 0)
        if snapshot in (None, w.HANDLE(-1).value):
            raise c.WinError(c.get_last_error())
        try:
            entry = ThreadEntry(size=c.sizeof(ThreadEntry))
            more = self.k.Thread32First(snapshot, c.byref(entry))
            while more:
                if entry.pid in pids:
                    key = f"{entry.pid}:{entry.tid}"
                    if key not in self.handles:
                        handle = self.k.OpenThread(0x0800, False, entry.tid)
                        if handle:
                            self.handles[key] = handle
                            if on_open is not None and not on_open(key, entry.pid, handle):
                                self.k.CloseHandle(self.handles.pop(key))
                more = self.k.Thread32Next(snapshot, c.byref(entry))
        finally:
            self.k.CloseHandle(snapshot)

    def times(self, handle):
        if self.k.GetThreadTimes(handle, *self.refs):
            made, ended, kernel, user = self.ticks
            return made.value, ended.value, kernel.value + user.value
        return None

    def sample(self, job, *, live_only=False, strict=True):
        idle, capacity = machine.system_times(self.k, strict=strict)
        accounting = machine.job_accounting(self.k, job, strict=strict) if job is not None else None
        self.ticks[1].value = 0
        values = {}
        for key, handle in self.handles.items():
            measured = self.times(handle)
            if measured and (not live_only or not measured[1]):
                values[key] = measured[2]
        return {"idle": idle, "capacity": capacity, "job": accounting.user + accounting.kernel if accounting else None,
                "threads": values}


class Sampler:
    """Samples every `interval` seconds until `stop()`. Give it a Job handle (the suite's App.job) or a fixed set of
    process ids; it opens only threads of those processes, for query, and never signals or stops anything. It looks for
    new threads at every sample, so a thread born between two samples is counted from its birth."""

    def __init__(self, job=None, pids=None, interval=0.2, refresh=0.0):
        if (job is None) == (pids is None):
            raise ValueError("sample a Job or a set of process ids")
        self.counters = ThreadCounters()
        self.k = self.counters.k
        self.job, self.fixed, self.interval, self.refresh = job, set(pids or ()), interval, refresh
        self.infos, self.exes, self.samples, self.errors = {}, {}, [], []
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
            self.counters.close()

    def pids(self):
        if self.job is None:
            return self.fixed
        return set(machine.job_pids(self.k, self.job))

    def exe(self, pid):
        if pid not in self.exes:
            handle = self.k.OpenProcess(0x1000, False, pid)
            name = None
            if handle:
                try:
                    name = machine.process_image(self.k, handle)
                finally:
                    self.k.CloseHandle(handle)
            self.exes[pid] = name.lower() if name else str(pid)
        return self.exes[pid]

    def name(self, handle):
        text = c.c_wchar_p()
        if self.k.GetThreadDescription(handle, c.byref(text)) >= 0 and text.value:
            found = text.value
            self.k.LocalFree(text)
            return found
        return UNNAMED

    def discover(self):
        for key, info in self.infos.items():
            if info["name"] == UNNAMED:
                info["name"] = self.name(self.counters.handles[key])
        self.counters.discover(self.pids(), self.record_thread)

    def record_thread(self, key, pid, handle):
        measured = self.counters.times(handle)
        if not measured:
            return False
        self.infos[key] = {"exe": self.exe(pid), "name": self.name(handle),
                           "bornMs": measured[0] / TICKS_PER_MS - EPOCH_OFFSET_MS}
        return True

    def sample(self):
        if time.monotonic() - self.seen >= self.refresh:
            self.discover()
            self.seen = time.monotonic()
        counters = self.counters.sample(self.job, strict=False)
        own = self.counters.times(self.k.GetCurrentThread())
        return {"at": time.time_ns() / 1e6, **counters, "sampler": own[2] / TICKS_PER_MS if own else 0.0}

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
