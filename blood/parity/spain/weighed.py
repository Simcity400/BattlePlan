"""Runs a program and tells its time, processor time and most private memory (Windows):   python weighed.py PROGRAM ARGS .."""
import ctypes, subprocess, sys, time
from ctypes import wintypes as w


class Counters(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [(n, ctypes.c_size_t) for n in ("peak_set", "set", "a", "b", "c", "d", "pagefile", "peak_pagefile")]


begun = time.monotonic()
running = subprocess.Popen(sys.argv[1:])
running.wait()
took, handle = time.monotonic() - begun, int(running._handle)
made, ended, kernel, user = (w.FILETIME() for _ in range(4))
ctypes.windll.kernel32.GetProcessTimes(w.HANDLE(handle), *map(ctypes.byref, (made, ended, kernel, user)))
held = Counters(cb=ctypes.sizeof(Counters))
ctypes.windll.psapi.GetProcessMemoryInfo(w.HANDLE(handle), ctypes.byref(held), held.cb)
seconds = sum(t.dwHighDateTime * 2**32 + t.dwLowDateTime for t in (kernel, user)) / 1e7
print(f"exit {running.returncode}, {took:.0f} s, {seconds:.0f} s of a processor, at most {held.peak_pagefile / 2**20:.0f} MiB committed, {held.peak_set / 2**20:.0f} MiB in memory", flush=True)
sys.exit(running.returncode)
