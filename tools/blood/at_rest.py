"""Tells when a program has nothing left to do, from outside and without its help.

A map brings its pieces in from many threads, one after the other. On a busy computer a thread can wait a minute for its
turn, and all that time the picture stands still, so equal pictures alone don't show that everything has arrived. The
system knows better: a thread that has work is running or waits for a processor, and the program's time grows.

PAGES, SYSTEM_CALL    why Windows says a thread waits: for a page of a file; for a call, a read of a file or an ear at a pipe
READ                  a read of a file takes less. A thread that ever waited longer in a call listens, and goes on doing so
TICK, SHARE           what threads cost that only look around now and then: one tick of the system's clock, and a share
"""
import ctypes
import os
from pathlib import Path
import struct
import time

WAITING = 5
PAGES, SYSTEM_CALL = (2, 9), (0, 7)
PROCESS_LIST = 5
THREADS_AT, THREAD_SIZE = 256, 80
LONG_ENOUGH = 0.4
TICK, SHARE = 0.016, 0.02
READ = 1.0


class Program:
    """A running program, looked at from outside."""

    def __init__(self, pid):
        self.pid, self.calls, self.listeners = pid, {}, set()

    def threads(self):
        """Whether each thread waits for others to give it work, by its number, and the processor seconds the program has used."""
        return self.windows() if os.name == "nt" else self.linux()

    def windows(self):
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
            if struct.unpack_from("<Q", held, at + 80)[0] == self.pid:
                break
            if not after:
                raise OSError(f"the program {self.pid} has ended")
            at += after
        found, used, now, calls = {}, 0, time.monotonic(), {}
        for place in range(at + THREADS_AT, at + THREADS_AT + count * THREAD_SIZE, THREAD_SIZE):
            used += sum(struct.unpack_from("<qq", held, place))
            thread, (switches, state, reason) = struct.unpack_from("<Q", held, place + 48)[0], struct.unpack_from("<III", held, place + 64)
            idle = state == WAITING and reason not in PAGES
            if idle and reason in SYSTEM_CALL and thread not in self.listeners:
                before = self.calls.get(thread)
                calls[thread] = before if before and before[0] == switches else (switches, now)
                if idle := now - calls[thread][1] >= READ:
                    self.listeners.add(thread)
            found[thread] = idle
        self.calls = calls
        return found, used / 1e7

    def linux(self):
        found, used = {}, 0
        for path in Path(f"/proc/{self.pid}/task").iterdir():
            try:
                fields = (path / "stat").read_text().rpartition(")")[2].split()
            except OSError:
                continue
            found[int(path.name)] = fields[0] not in "RD"
            used += int(fields[11]) + int(fields[12])
        return found, used / os.sysconf("SC_CLK_TCK")

    def rest(self, limit, long_enough=LONG_ENOUGH):
        """Returns whether the program came to rest within `limit` seconds: for a while it used next to no time, and in that
        while each of its threads was seen waiting for work. A thread that is kept from its work by others never is."""
        end, began = time.monotonic() + limit, None
        while time.monotonic() < end:
            found, used = self.threads()
            now = time.monotonic()
            if began is None or used - before > TICK + SHARE * (now - began):
                began, before, idle = now, used, set()
            idle.update(thread for thread, waits in found.items() if waits)
            if now - began >= long_enough and idle.issuperset(found):
                return True
            time.sleep(long_enough / 8)
        return False
