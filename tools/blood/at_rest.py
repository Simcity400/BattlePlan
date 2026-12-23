"""Tells when a program has nothing left to do, from outside and without its help.

A map brings its pieces in from many threads, one after the other. On a busy computer a thread can wait a minute for its
turn, and all that time the picture stands still, so equal pictures alone don't show that everything has arrived. The
system knows better: a thread that has work is running or waits for a processor, and the program's time grows.
"""
import ctypes
import os
from pathlib import Path
import struct
import time

WAITING = 5
PROCESS_LIST = 5
THREADS_AT, THREAD_SIZE = 256, 80
LONG_ENOUGH = 0.4
# Threads that only look around now and then cost next to nothing. The first number is one tick of the system's clock.
TICK, SHARE = 0.016, 0.02


def threads(pid):
    """Whether each thread waits for something, by its number, and the processor seconds the whole program has used."""
    return windows(pid) if os.name == "nt" else linux(pid)


def windows(pid):
    ask, size = ctypes.WinDLL("ntdll").NtQuerySystemInformation, 1 << 21
    while True:
        held, needed = ctypes.create_string_buffer(size), ctypes.c_ulong()
        status = ask(PROCESS_LIST, held, size, ctypes.byref(needed)) & 0xFFFFFFFF
        if status == 0:
            break
        if status != 0xC0000004:
            raise OSError(f"Windows does not list its processes: {status:#x}")
        size = needed.value + (1 << 16)
    at = 0
    while True:
        after, count = struct.unpack_from("<II", held, at)
        if struct.unpack_from("<Q", held, at + 80)[0] == pid:
            break
        if not after:
            raise OSError(f"the program {pid} has ended")
        at += after
    found, used = {}, 0
    for place in range(at + THREADS_AT, at + THREADS_AT + count * THREAD_SIZE, THREAD_SIZE):
        used += sum(struct.unpack_from("<qq", held, place))
        found[struct.unpack_from("<Q", held, place + 48)[0]] = struct.unpack_from("<I", held, place + 68)[0] == WAITING
    return found, used / 1e7


def linux(pid):
    found, used = {}, 0
    for path in Path(f"/proc/{pid}/task").iterdir():
        try:
            fields = (path / "stat").read_text().rpartition(")")[2].split()
        except OSError:
            continue
        found[int(path.name)] = fields[0] not in "RD"
        used += int(fields[11]) + int(fields[12])
    return found, used / os.sysconf("SC_CLK_TCK")


def wait(pid, limit, long_enough=LONG_ENOUGH):
    """Returns whether the program came to rest within `limit` seconds: for a while it used next to no time, and in that
    while each of its threads was seen waiting. A thread that is kept from its work by others never is."""
    end, began = time.monotonic() + limit, None
    while time.monotonic() < end:
        found, used = threads(pid)
        now = time.monotonic()
        if began is None or used - before > TICK + SHARE * (now - began):
            began, before, idle = now, used, set()
        idle.update(thread for thread, waits in found.items() if waits)
        if now - began >= long_enough and idle.issuperset(found):
            return True
        time.sleep(long_enough / 8)
    return False
