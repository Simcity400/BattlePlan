"""Experiment 1 of the data design: how long it takes to unpack and to read, on 1, 2, 4 and all cores (Python 3.11+).

    python tools/blood.py ticket timing --why "DD 1" -- python blood/parity/R3/bench.py EXE RECORDING HOURS LIST ... [--rounds N]

Run it on a quiet computer only: on a busy one its figures say nothing. EXE is `parity_r3.main`, built for an old processor
(`tools/blood.py build`). HOURS is a file of blood/parity/hours. A LIST names columns, a line `TABLE FIELD` for each by their
numbers: those of a page, or of the map's camera. `columns.py` beside this file makes them out of names.

For each number of cores it prints what `bench` says with libzstd and with Blood's own decoder. The figures that count are
those of 4 cores: 1.4 GB/s a thread, 8 threads on 4 cores at least 3 times one, a page in 1.5 ms, from kept sections in 0.75,
and the map's far columns in 1.4 ms at the 95th.
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys


def limited(command, cores):
    """Two threads a core, on the first cores alone. Blood counts all processors of the computer, so it is told how many. A
    child begins with the mask of its parent, which gets its own one back afterwards."""
    environment = dict(os.environ)
    if not cores:
        return subprocess.run(command, capture_output=True, text=True, env=environment)
    environment["BLOOD_THREADS"] = str(2 * cores)
    mask = (1 << 2 * cores) - 1
    if os.name == "nt":
        import ctypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.GetCurrentProcess.restype = ctypes.c_void_p
        kernel.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        kernel.GetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_size_t), ctypes.POINTER(ctypes.c_size_t)]
        before, every = ctypes.c_size_t(), ctypes.c_size_t()
        if not kernel.GetProcessAffinityMask(kernel.GetCurrentProcess(), ctypes.byref(before), ctypes.byref(every)):
            raise ctypes.WinError(ctypes.get_last_error())
        if not kernel.SetProcessAffinityMask(kernel.GetCurrentProcess(), mask):
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            return subprocess.run(command, capture_output=True, text=True, env=environment)
        finally:
            kernel.SetProcessAffinityMask(kernel.GetCurrentProcess(), before.value)
    return subprocess.run(["taskset", hex(mask), *command], capture_output=True, text=True, env=environment)


def main():
    parser = argparse.ArgumentParser(prog="python blood/parity/R3/bench.py")
    for name in ("exe", "recording", "hours"):
        parser.add_argument(name, type=Path)
    parser.add_argument("lists", type=Path, nargs="+")
    parser.add_argument("--rounds", type=int, default=5)
    options = parser.parse_args()
    failed = 0
    for cores in (4, 1, 2, 0):
        for own in ([], ["--own-zstd"]):
            whole = limited([str(options.exe), "whole", str(options.recording), "recorded", str(options.rounds), *own], cores)
            print(f"\n== {cores or 'all'} cores, {'Blood' if own else 'libzstd'}, everything that is recorded\n{whole.stdout}{whole.stderr}", flush=True)
            failed += whole.returncode != 0
            for columns in options.lists:
                done = limited([str(options.exe), "bench", str(options.recording), str(options.hours), str(columns), str(options.rounds), *own], cores)
                print(f"-- {columns.stem}\n{done.stdout}{done.stderr}", flush=True)
                failed += done.returncode != 0
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
