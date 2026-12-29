"""The collector's first runs in the real game: steps B1 to B9, one after the other, and none after the first surprise.

    python parity/Z4/game.py build --programs DIR --out OUT (--ship-programs DIR | --rust-programs)
        makes the three DLLs beside the selected recorder, and looks each of them over. Starts no game.
    python tools/blood.py ticket game --why "Z4: the collector's first runs" -- \\
        python parity/Z4/game.py run --out OUT --game HOI4.EXE --save A.hoi4 --other-save B.hoi4 --profiles DIR
        plays them. OUT is that of `build`; each run makes a new folder run01, run02 .. in it. DIR takes a user folder of its
        own for each run, and has no hyphen in its path (the game splits its arguments there). The saves are copied; use one
        from a war, so that capitals change within the ten days. Start it in the background: B1 and B2 take some minutes, and
        some steps wait a quarter of an hour for somebody at the desk.
    python parity/Z4/game.py check
        tries everything here that needs no game. `standin.py` beside this file plays all steps with a program that only
        pretends to be the game.

--programs is a folder with today's battleplan-cli.exe, battleplan-recorder.exe, battleplan.exe and the collector.dll they were
built with. Its CLI reads the clock and its collector records the save for comparison. --ship-programs supplies the Blood
recorder, CLI and runtime libraries. --rust-programs deliberately drives our DLL with today's programs.

--steps B1,B2 plays only these, --days N plays so many days in B3 instead of ten, --clicks FILE names the points to click for loading a save and for the main menu ({"load other":
[[x, y], ...], "load first": ..., "menu": ..., "save": ..., "quit": ...}, in pixels of the window). Without it the script says
what somebody has to do in the game, and waits until the game's own clock shows that it happened. --limit MINUTES ends all of it
in any case.

The computer plays every country from the first hour on: after every load the game's console gets the word `observe`, and the game's own
memory has to say that it worked (`Observing`).

The game gets the settings in `user/`: a window, no sound, no autosave, nothing for Steam's cloud. It loads no mod, and every DLC that
the copy has (`PLAIN`). It opens a save only with exactly the DLC and mods that the save was made with, so new_saves.py makes the saves
with the same line, and makes them again when the copy gets another DLC. The user's own Paradox folder is neither read nor written. The game, the recorder and all that they start lie in one Windows job, which ends them when this script
ends, also if somebody kills it.

What each step shows (collector-contract.md 10.3, collector-check.md 6.2):
  B1  loads, checks every site against the running game, reads the clock 100 times, makes no hook, leaves
  B2  two hooks in the paused game, then all; taken out again without an hour played; every byte of the game's code is back, and
      the game plays on
  B3  ten days at top speed: every hour once, one campaign, no capital changed without a mark; detached while the game runs. What the hooks
      cost the game is no question for this script: pace.py measures it
  B4  four times more in the same process: no thread, handle or memory stays
  B5  another save, the main menu, the first save again: hours stop and go on, each world by itself; detached in the menu
  B6  the game quits, once after a detach and once with the hooks in place: its own exit code, no crash folder
  B7  the same paused save with today's collector: the same hour, campaign and capitals; and the date on the screen, by eye
  B8  a trap of ours in the reading of the 50th hour: the game plays on, nothing after that hour is recorded, the DLL leaves
  B9  the collector comes while the game writes a save, and while it loads one

Refuses to start or to attach while another recorder runs, the user's own included, and stops when one is started meanwhile.

Stops at once, and puts nothing more into the game, when anything is not as it must be: a site or a reading of the clock, a hook
that can't be taken out, a DLL that stays, a window that doesn't answer for five seconds while hours are played, a crash folder. A
dump of the game is written first, and the reason names what was being done. What a run couldn't show, though nothing was wrong, stands in its last line.
"""
import argparse
import binascii
import contextlib
from enum import IntEnum
import ctypes as c
import hashlib
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(HERE), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]
import machine
import identity

PROGRAMS = ("battleplan-cli.exe", "battleplan-recorder.exe", "battleplan.exe")
RECORDER = "battleplan-recorder.exe"
OF_BLOOD = b"--recorder-helper"
"""How our recorder starts itself a second time. Today's has no such word, and `dev record` of its battleplan-cli.exe goes through battleplan.exe to its battleplan-recorder.exe."""
FLAVOURS = {"few": "ship-few", "ship": "ship", "rehearsal": "ship-rehearsal"}
STEPS = ("B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8", "B9")
DAY = 24
MENU = 50_000_000
"""The game's hour in its main menu is less, that of every campaign more."""
NO_JOURNAL = "no campaign journal found"
TAKES_OVER = "Taking over the recording left by a recorder that stopped"
ENDS_LEFT = "Ending the recording left by a recorder that stopped"
NOBODY_READS = "nobody reads it yet"
"""How the cause ends of a family that the DLL leaves out on purpose (all but two in `ship-few`), and of
each that stands on one."""
HAS_NONE = "it has no hooks"
"""The cause of a family whose unit is not in this DLL yet: hooks.def names it and has no hook of it."""
DISABLED = ("operation outcomes disabled by attach config", "politics_capture disabled by attach config",
            "not recorded in this capture mode", "map event family disabled by attach config")
"""The refusals of unwanted() in hookup.blood, also at the end of a forwarder's cause."""
SPACE, PLUS, MINUS, CONSOLE, TOP_SPEED = 0x20, 0x6B, 0x6D, 0xC0, 4


PLAIN = {"enabled_mods": [], "disabled_dlcs": []}


class Outcome(IntEnum):
    PASS = 0
    FAIL = 1
    NOT_SHOWN = 2

    @property
    def label(self):
        return self.name.replace("_", " ")


class Stop(Exception):
    """A stop rule. Look first; don't try again."""


def ends_with_us():
    """A Windows job that ends all that is in it when this script ends, and limits nothing. `OwnedJob.configure` always limits the
    priority class as well, and then SetThreadPriority says yes to every thread in it and does nothing. No user's game is like that,
    and on a full computer a stop of its threads took 13 seconds instead of 2 ms (the run of 24 December)."""
    job, limits = machine.OwnedJob(), machine.ExtendedJobLimits()
    limits.basic.flags = KILL_ON_JOB_CLOSE
    machine.checked(job.k.SetInformationJobObject(job.handle, 9, c.byref(limits), c.sizeof(limits)))
    return job


KILL_ON_JOB_CLOSE = 0x2000
RAISES = """import ctypes
k = ctypes.WinDLL("kernel32")
k.GetCurrentThread.restype = ctypes.c_void_p
own = ctypes.c_void_p(k.GetCurrentThread())
k.SetThreadPriority(own, 15)
print(k.GetThreadPriority(own))"""
LONGEST_STOP_US = 46_875


def stops(progress, what):
    """What the collector says of its stops of the game: how many there were, their time in all and the longest of those that it
    finished, in microseconds, how many it let go unfinished, and the longest of these. A finished stop took less than two ticks of
    the clock, 31 ms, or else the thread that watches the time would have ended it; until Windows notices that two ticks are over a
    third one may pass, and that is LONGEST_STOP_US. One that was let go lasted until that thread had its turn, and nothing was changed
    in it: on a full computer 47 to 50 ms have been seen. That says that the computer is full, not that something is wrong."""
    found = re.findall(rf" {what} stops=(\d+) total_us=(\d+) longest_us=(\d+) let_go=(\d+) longest_let_go_us=(\d+)$", progress, re.M)
    counts = [tuple(map(int, one)) for one in found]
    return tuple(add(one[i] for one in counts) for i, add in enumerate((sum, sum, max, sum, max))) if counts else None


class Observing:
    """Who plays, in the words of `parity_z4 players`, which reads it from the game's memory (apps/parity/Z4/players.blood says what the
    word `observe` sets there, and that a save doesn't keep it). `alone`: nobody plays here or elsewhere, and the computer plays
    every country there is."""

    def __init__(self, said):
        found = re.fullmatch(r"played (\d+), viewed \d+, people play (nobody|[\d ]+), the computer (\d+) of (\d+) countries", said.strip())
        if not found:
            raise Stop(f"nobody can say who plays in the game: {said.strip()}")
        self.said, self.alone = found[0], found[1] == "0" and found[2] == "nobody" and found[3] == found[4] != "0"


def let_the_computer_play(who, type_it, press):
    """Types `observe` until the game's memory says that the computer plays every country, and answers what it says last. The word
    itself is no switch: said again it changes nothing. The key that opens the console and shuts it is one, and a key may get lost while
    the game draws its first pictures. Whoever typed in vain doesn't know whether the console is open, so he presses the key once
    alone before he tries again."""
    for again in range(TRIES):
        if (now := who()).alone:
            break
        if again:
            press(CONSOLE)
            time.sleep(0.5)
        type_it("observe")
        time.sleep(1.5)
        now = who()
    return now


TRIES = 6


class Module(c.Structure):
    _fields_ = [("size", w.DWORD), ("module", w.DWORD), ("process", w.DWORD), ("a", w.DWORD), ("b", w.DWORD), ("base", c.c_void_p),
                ("bytes", w.DWORD), ("handle", w.HMODULE), ("name", w.WCHAR * 256), ("path", w.WCHAR * 260)]


class ThreadEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("thread", w.DWORD), ("process", w.DWORD), ("a", w.LONG), ("b", w.LONG), ("flags", w.DWORD)]


class Memory(c.Structure):
    _fields_ = [("size", w.DWORD), ("faults", w.DWORD), *[(f"n{i}", c.c_size_t) for i in range(9)]]


def windows():
    k, u = c.WinDLL("kernel32", use_last_error=True), c.WinDLL("user32", use_last_error=True)
    k.OpenProcess.restype = k.CreateToolhelp32Snapshot.restype = w.HANDLE
    k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.DWORD]
    k.ReadProcessMemory.argtypes = [w.HANDLE, c.c_void_p, c.c_void_p, c.c_size_t, c.POINTER(c.c_size_t)]
    k.Module32FirstW.argtypes = k.Module32NextW.argtypes = [w.HANDLE, c.POINTER(Module)]
    k.Thread32First.argtypes = k.Thread32Next.argtypes = [w.HANDLE, c.POINTER(ThreadEntry)]
    k.GetProcessHandleCount.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
    k.K32GetProcessMemoryInfo.argtypes = [w.HANDLE, c.POINTER(Memory), w.DWORD]
    k.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
    k.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
    k.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
    k.CloseHandle.argtypes = k.GetPriorityClass.argtypes = [w.HANDLE]
    k.SetPriorityClass.argtypes = [w.HANDLE, w.DWORD]
    k.CreateFileW.restype = w.HANDLE
    k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p, w.DWORD, w.DWORD, w.HANDLE]
    k.IsProcessInJob.argtypes = [w.HANDLE, w.HANDLE, c.POINTER(w.BOOL)]
    u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    u.IsHungAppWindow.argtypes = u.IsWindowVisible.argtypes = [w.HWND]
    return k, u


def fence(process, threads):
    """Gives a program the last so many of the computer's threads. Answers those it has then."""
    k = machine.kernel32()
    handle = k.OpenProcess(0x1200, False, process)
    if not handle:
        return None
    own, whole = c.c_size_t(), c.c_size_t()
    k.GetProcessAffinityMask(handle, c.byref(own), c.byref(whole))
    if threads:
        k.SetProcessAffinityMask(handle, last_of(whole.value, threads))
        k.GetProcessAffinityMask(handle, c.byref(own), c.byref(whole))
    k.CloseHandle(handle)
    return own.value


def last_of(whole, threads):
    places = [i for i in range(64) if whole >> i & 1]
    return sum(1 << i for i in places[-threads:])


class Game:
    """One process of the game, by its number. Reads it, and posts keys to its window as somebody at the desk would."""

    def __init__(self, process):
        self.k, self.u = windows()
        self.process, self.window = process, None
        self.handle = self.k.OpenProcess(0x100411 | 0x40, False, process)
        if not self.handle:
            raise OSError(c.get_last_error(), f"process {process} can't be opened")

    def running(self):
        return self.k.WaitForSingleObject(self.handle, 0) == 0x102

    def session_id(self):
        """Match recordings of one running game by its process creation time in FILETIME ticks."""
        times = machine.process_times(self.k, self.handle)
        if times is None:
            raise c.WinError(c.get_last_error())
        return times[0]

    def raise_it(self):
        """One class above normal, for this process alone. Beside hundreds of busy threads of ours the game got a twentieth of a processor, and what a hook costs was measured with every cache emptied (25 December)."""
        ABOVE_NORMAL = 0x8000
        handle = self.k.OpenProcess(0x1200, False, self.process)
        try:
            return bool(handle and self.k.SetPriorityClass(handle, ABOVE_NORMAL) and self.k.GetPriorityClass(handle) == ABOVE_NORMAL)
        finally:
            if handle:
                self.k.CloseHandle(handle)

    def exit_code(self):
        code = w.DWORD()
        self.k.GetExitCodeProcess(self.handle, c.byref(code))
        return code.value

    def _each(self, flags, entry, first, following):
        shot = self.k.CreateToolhelp32Snapshot(flags, self.process)
        for _ in range(20):
            if shot not in (None, w.HANDLE(-1).value):
                break
            time.sleep(0.1)
            shot = self.k.CreateToolhelp32Snapshot(flags, self.process)
        else:
            raise OSError(c.get_last_error(), "the game's modules or threads can't be listed")
        entry.size = c.sizeof(entry)
        there = first(shot, c.byref(entry))
        while there:
            yield entry
            there = following(shot, c.byref(entry))
        self.k.CloseHandle(shot)

    def modules(self):
        return [(m.name, m.base, m.bytes) for m in self._each(0x18, Module(), self.k.Module32FirstW, self.k.Module32NextW)]

    def collectors(self):
        return [Path(m.path) for m in self._each(0x18, Module(), self.k.Module32FirstW, self.k.Module32NextW)
                if m.name.lower() == identity.DLL]

    def threads(self):
        return sum(t.process == self.process for t in self._each(4, ThreadEntry(), self.k.Thread32First, self.k.Thread32Next))

    def counts(self):
        handles, memory = w.DWORD(), Memory()
        self.k.GetProcessHandleCount(self.handle, c.byref(handles))
        self.k.K32GetProcessMemoryInfo(self.handle, c.byref(memory), c.sizeof(memory))
        return {"threads": self.threads(), "handles": handles.value, "private MiB": memory.n8 >> 20, "faults": memory.faults}

    def read(self, at, length):
        into, got = c.create_string_buffer(length), c.c_size_t()
        if not self.k.ReadProcessMemory(self.handle, at, into, length, c.byref(got)) or got.value != length:
            raise OSError(c.get_last_error(), f"the game can't be read at {at:#x}")
        return into.raw

    def code(self, name="hoi4.exe"):
        """Every byte of the program that can run, by its place."""
        base = next(base for known, base, _ in self.modules() if known.lower() == name)
        head = self.read(base, 4096)
        pe = struct.unpack_from("<I", head, 0x3C)[0]
        count, optional = struct.unpack_from("<H", head, pe + 6)[0], struct.unpack_from("<H", head, pe + 20)[0]
        parts = {}
        for i in range(count):
            size, at = struct.unpack_from("<II", head, pe + 24 + optional + 40 * i + 8)
            if struct.unpack_from("<I", head, pe + 24 + optional + 40 * i + 36)[0] & 0x20000000:
                parts[at] = self.read(base + at, size)
        return parts

    def find_window(self):
        found = []

        @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        def look(window, _):
            owner, box = w.DWORD(), w.RECT()
            self.u.GetWindowThreadProcessId(window, c.byref(owner))
            if owner.value == self.process and self.u.IsWindowVisible(window) and self.u.GetWindowRect(window, c.byref(box)):
                width, height = box.right - box.left, box.bottom - box.top
                if width >= 640 and height >= 480:
                    found.append((width * height, window))
            return True

        self.u.EnumWindows(look, 0)
        self.window = max(found)[1] if found else None
        return self.window

    def key(self, code):
        scan = self.u.MapVirtualKeyW(code, 0) & 0xFF
        self.u.PostMessageW(self.window, 0x100, code, 1 | scan << 16)
        time.sleep(0.06)
        self.u.PostMessageW(self.window, 0x101, code, 1 | scan << 16 | 3 << 30)

    def hangs(self):
        return bool(self.window and self.u.IsHungAppWindow(self.window))

    def dump(self, path):
        """The stacks of all threads and what lies near them. It holds memory of the game: it stays in the capture folder."""
        import msvcrt
        with open(path, "wb") as out:
            c.WinDLL("dbghelp").MiniDumpWriteDump(w.HANDLE(self.handle), self.process, w.HANDLE(msvcrt.get_osfhandle(out.fileno())), 0x1041, None, None, None)


def changes(before, after):
    """The stretches of code that differ: place and length. Bytes with fewer than 16 equal ones between them are one."""
    found = []
    for at, old in before.items():
        new = after[at]
        if old == new:
            continue
        for part in range(0, len(old), 4096):
            if old[part:part + 4096] == new[part:part + 4096]:
                continue
            for i in range(part, min(part + 4096, len(old))):
                if old[i] != new[i]:
                    if found and at + i - found[-1][0] - found[-1][1] < 16:
                        found[-1][1] = at + i - found[-1][0] + 1
                    else:
                        found.append([at + i, 1])
    return [tuple(one) for one in found]


def only_there(changed, sites):
    """Whether each of these places was changed, and no other. Two that lie close together may be one stretch."""
    LONGEST = 16
    untouched = [site for site in sites if not any(at < site + LONGEST and at + length > site for at, length in changed)]
    foreign = [at for at, length in changed if not any(at < site + LONGEST and at + length > site for site in sites)]
    return not untouched and not foreign, f"{len(untouched)} as before {[f'{at:#x}' for at in untouched[:5]]}, {len(foreign)} elsewhere {[f'{at:#x}' for at in foreign[:5]]}"


def families_in(hooks):
    """The families of a joined hooks.def that have a hook, by their names in the status, which aren't always those in the lines. One
    without any stays out: its unit is not in this DLL yet."""
    named = dict(re.findall(r'^FAMILY\((\w+), "([^"]+)"', hooks, re.M))
    return {named[one] for one in re.findall(r"^(?!FAMILY|MARKS|NOTE|OWN|PASS)[A-Z_]+\(\w+, (\w+),", hooks, re.M)}


def essential_families_in(hooks):
    """Status names of non-OPTIONAL families in a joined hooks.def; these must never be excused when missing."""
    return {status_name for _, status_name, kind in re.findall(r'^FAMILY\((\w+),\s*"([^"]+)",\s*([^,)]+)', hooks, re.M) if kind.strip() != "OPTIONAL"}


def commented_hooks_in(hooks):
    """Lines that hide a hook or macro behind a comment (any comment other than the generated join.py banner)."""
    bad = []
    for raw in hooks.splitlines():
        row = raw.strip()
        if not row:
            continue
        if row.startswith("/*"):
            if row.startswith("/* Written by ") and row.endswith("*/") and not re.search(r"\b(?:HOOK|CALL|CALL_SEEN|INDIRECT|COUNTED|COUNTED_CALL|PUSH_FRAME|TAP|PASS|FAMILY)\s*\(", row):
                continue
            bad.append(row)
        elif row.startswith("//"):
            bad.append(row)
    return bad


def expected_hook_exports(hooks):
    """Parse a joined hooks.def and return retained callback export roles and family metadata."""
    noted = {m.group(1) for line in hooks.splitlines() if (m := re.match(r"^\s*NOTE\((\w+)", line))}
    families = {}
    roles = {"before": set(), "after": set(), "notice": set()}
    by_kind = {}
    for raw in hooks.splitlines():
        row = raw.strip()
        if m := re.match(r'^FAMILY\((\w+),\s*"([^"]+)",\s*([^,)]+)', row):
            fid, status_name, kind = m.groups()
            families[fid] = {"status": status_name, "essential": kind.strip() != "OPTIONAL", "hooks": []}
            continue
        if m := re.match(r"^(HOOK|CALL|CALL_SEEN|INDIRECT|COUNTED|COUNTED_CALL|PUSH_FRAME|TAP|PASS)\((\w+),\s*(\w+),\s*(\w+),\s*(\w+),\s*(\w+)", row):
            kind, name, fam, _marks, _duty, asks = m.groups()
            by_kind[kind] = by_kind.get(kind, 0) + 1
            if fam in families:
                families[fam]["hooks"].append(name)
            if asks in ("BEFORE", "BOTH"):
                roles["before"].add(f"core_{name}_before")
            if asks in ("AFTER", "BOTH"):
                roles["after"].add(f"core_{name}_after")
            if asks == "NOTICE":
                if kind == "TAP" and name in noted:
                    roles["before"].add(f"core_{name}_before")
                else:
                    roles["notice"].add(f"core_{name}_notice")
    return {"roles": roles, "families": families, "by_kind": by_kind}


def judge_failed_families(out, with_hooks, essential=frozenset(), placeless=frozenset(), expected_unread=frozenset(), expected_disabled=frozenset()):
    """Classify failed_hook_families strictly: essential families are never excused, and cause suffixes only excuse explicitly expected families."""
    unread, disabled, empty, without_site, wrong = [], [], [], [], []
    for family in out or []:
        name, cause, site = family.get("family", ""), family.get("cause", ""), family.get("site", "")
        if name in essential:
            wrong.append(family)
        elif cause.endswith(NOBODY_READS) and (expected_unread is None or name in expected_unread):
            unread.append(family)
        elif cause.split(": ")[-1] in DISABLED and (expected_disabled is None or name in expected_disabled):
            disabled.append(family)
        elif cause == HAS_NONE and name not in with_hooks:
            empty.append(family)
        elif site and set(site.split(", ")) <= placeless:
            without_site.append(family)
        else:
            wrong.append(family)
    return {"unread": unread, "disabled": disabled, "empty": empty, "placeless": without_site}, wrong


SHIP_HOUR_STAGES = frozenset({
    "pass", "sampling", "workers", "events", "army", "people", "intel",
    "production", "government", "designs", "air", "naval", "projects",
    "world", "combat", "economy", "core",
})
"""The 17 stages of a shipped full recording (`Costs.stages` in collector/capture/sampling/costs.blood)."""


def judge_hour_stages(status, required_stages=SHIP_HOUR_STAGES):
    """Verify hour_stages.totals has every required stage with a consistent positive call count matching recorded reading hours."""
    stages = (status or {}).get("hour_stages")
    if stages is None:
        return [f"missing hour_stages (expected {', '.join(sorted(required_stages))})"] if required_stages else []
    totals = stages.get("totals") or []
    by_stage = {}
    errors = []
    for entry in totals:
        if not isinstance(entry, dict) or "stage" not in entry:
            continue
        name = entry["stage"]
        raw_calls = entry.get("calls")
        if isinstance(raw_calls, bool) or not isinstance(raw_calls, int):
            errors.append(f"stage '{name}' has non-integer calls {raw_calls!r}")
            continue
        if name in by_stage:
            errors.append(f"duplicate stage '{name}' in hour_stages.totals")
            continue
        by_stage[name] = raw_calls
    hours = int((status or {}).get("hours") or 0)
    reading = (status or {}).get("reading")
    reading_hours = None
    if isinstance(reading, dict) and any(isinstance(reading.get(k), dict) and "hours" in reading[k] for k in ("ordinary", "midnight", "whole")):
        reading_hours = sum(int(reading[k].get("hours", 0)) for k in ("ordinary", "midnight", "whole") if isinstance(reading.get(k), dict))
    peak = max(by_stage.values(), default=0)
    must_be_positive = hours > 0 or (reading_hours is not None and reading_hours > 0) or peak > 0
    if reading_hours is not None:
        if hours > 0 and reading_hours <= 0:
            errors.append(f"reading has {reading_hours} hours while status reports hours={hours}")
        expected_calls = reading_hours
    elif by_stage:
        # Costs.stages assigns one shared call count to every stage.
        counts = list(by_stage.values())
        expected_calls = max(set(counts), key=lambda value: (counts.count(value), value))
    else:
        expected_calls = None
    for name in sorted(required_stages or ()):
        if name not in by_stage:
            errors.append(f"missing stage '{name}' in hour_stages.totals")
    for name, calls in sorted(by_stage.items()):
        if calls < 0:
            errors.append(f"stage '{name}' has negative calls {calls} (expected {expected_calls})")
        elif must_be_positive and calls == 0:
            errors.append(f"stage '{name}' has 0 calls (hours={hours}, expected={expected_calls})")
        elif expected_calls is not None and calls != expected_calls:
            errors.append(f"stage '{name}' has {calls} calls (expected {expected_calls})")
    return errors


def names_in(hooks):
    """The hooks of a joined hooks.def that have a site."""
    return set(re.findall(r"^(?!FAMILY|MARKS|NOTE|OWN)[A-Z_]+\((\w+),", hooks, re.M))


def places_in(listed):
    """What `parity_z4 sites` found: each hook with its place in this build."""
    return {name: int(place, 16) for name, place in re.findall(r"^(\w+) \(\w+\): 0x[0-9a-f]+ is (0x[0-9a-f]+),", listed, re.M)}


def absent_in(listed):
    """The hooks that it knows to have no place in this build (`WITHOUT` in apps/parity/Z4)."""
    return set(re.findall(r"^(\w+) \(\w+\): has no place in this build: ", listed, re.M))


def cdb_path(given=None):
    """Where `cdb.exe` lies: --cdb, BATTLEPLAN_CDB, blood.py config `cdb`, PATH, or Windows Kits."""
    saved_cdb = None
    with contextlib.suppress(Exception):
        import blood
        saved_cdb = blood.saved().get("cdb")
    roots = filter(None, (os.environ.get("ProgramFiles(x86)"), os.environ.get("ProgramFiles")))
    candidates = [given, os.environ.get("BATTLEPLAN_CDB"), saved_cdb, shutil.which("cdb.exe"),
                  *(str(Path(root) / "Windows Kits" / "10" / "Debuggers" / "x64" / "cdb.exe") for root in roots)]
    return next((one for one in candidates if one and Path(one).is_file()), None)


def stacks_in(text):
    """From `cdb -z GAME.dmp -c "~*k 200; q"`: (threads, game threads standing in collector, first thread's top frames)."""
    parts = re.split(r"\n(?=[.# \t]*\d+[ \t]+Id: )", text)[1:]
    in_ours = []
    for part in parts:
        frames = [line for line in part.splitlines() if re.match(r"^[0-9a-f`]{17}", line)]
        if any("collector" in frame.lower() for frame in frames) and not any("collector" in frame.lower() for frame in frames[-3:]):
            in_ours.append(part[:1800])
    first_frames = [line.split(None, 2)[2].strip() for line in parts[0].splitlines() if re.match(r"^[0-9a-f`]{17}", line) and len(line.split(None, 2)) == 3][:10] if parts else []
    return len(parts), in_ours, first_frames


def inspect_dump(path, cdb=None):
    """Reads only the dump (asks no symbol server). Answers `(threads, in_ours, first_frames, why_not)`."""
    program = cdb_path(cdb)
    if not program:
        return 0, [], [], "cdb.exe not found (pass --cdb, set BATTLEPLAN_CDB, or put `cdb` in blood/settings.json)"
    env = {key: value for key, value in os.environ.items() if key != "_NT_SYMBOL_PATH"}
    done = subprocess.run([program, "-z", os.path.abspath(path), "-c", "~*k 200; q"], capture_output=True, text=True, errors="replace", env=env, timeout=180)
    count, in_ours, top = stacks_in(done.stdout)
    if not count:
        return 0, [], [], f"cdb.exe read no threads from {Path(path).name} (exit {done.returncode})"
    return count, in_ours, top, None


def is_replaced_recording(log, current_session, status_state, earlier):
    """Match the last live spool, including a recorder taking over the resident collector."""
    if status_state != "recording" or (current_session in earlier and TAKES_OVER not in log):
        return False
    spools = re.findall(r"Spool:\s*[^\r\n]*[\\/]([^\s\\/]+)\s*$", log, re.M)
    if not spools or spools[-1] != current_session:
        return False
    tail = log.rsplit("Spool:", 1)[-1]
    if "Nothing was recorded in this session." in tail:
        return False
    return bool(re.search(r"^recording(?:; waiting for the first recorded game hour|: \d+ hours)", tail, re.M))


def other_recorders():
    """The recorders that run now: of each its process id, and where its program lies. With folders of its own ours doesn't see the
    user's, which would attach to the same game. Never close one: whoever started this decides. Of the `dev` commands only `dev record`
    attaches to a game, and a recorder's helper never does. One whose words can't be read is asked once more: it may be gone by then, and
    else it counts."""
    script = f""". '{ROOT / 'tools' / 'recorder-guard.ps1'}'
foreach ($one in @(Get-GameBlockingRecorder)) {{
    if (-not $one.CommandLine) {{ Start-Sleep -Milliseconds 300; $one = Get-CimInstance Win32_Process -Filter "ProcessId=$($one.ProcessId)" }}
    if ($one -and [string]$one.CommandLine -notmatch 'battleplan-recorder\\.exe"?\\s+(dev\\s+(?!record\\b|-|\\s)|--recorder-helper(\\s|$))') {{ "$($one.ProcessId) $($one.ExecutablePath)" }}
}}
'asked'"""
    said = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], capture_output=True, text=True, timeout=120).stdout.splitlines()
    if said[-1:] != ["asked"]:
        raise Stop("nobody could say whether another recorder runs")
    return [(int(process), path) for process, _, path in (line.partition(" ") for line in said[:-1])]


def date_of(hour):
    """The game's date of an hour, as it stands on the screen. A year has 365 days."""
    days, of_day = divmod(hour, 24)
    year, day = divmod(days, 365)
    month = 0
    for month, length in enumerate((31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31), 1):
        if day < length:
            break
        day -= length
    return f"{year - 5000}.{month}.{day + 1}.{of_day + 1}"


def small_records(content):
    """The small recording of `collector.capture`: its frames, and its end or None. ValueError when a record is damaged."""
    frames, end, at = [], None, 0
    while len(content) - at >= 8:
        length, inverted = struct.unpack_from("<II", content, at)
        if inverted != length ^ 0xFFFFFFFF:
            raise ValueError(f"the length at byte {at} is damaged")
        record = content[at + 8:at + 8 + length]
        if len(content) - at < length + 12:
            break
        if binascii.crc32(record) != struct.unpack_from("<I", content, at + 8 + length)[0]:
            raise ValueError(f"the record at byte {at} is damaged")
        at += length + 12
        kind = struct.unpack_from("<I", record)[0]
        if kind == 2:
            names = "hour play_time load_signal speed busy lost_before world placement loaded late has_marks unmarked campaign".split()
            fields = struct.unpack_from("<iQqiIQQIIIIQI", record, 4)
            frame = dict(zip(names, fields))
            place = 4 + struct.calcsize("<iQqiIQQIIIIQI")
            frame["campaign"] = record[place:place + fields[-1]].decode("ascii", "replace")
            place += fields[-1]
            rows = struct.unpack_from("<I", record, place)[0]
            frame["capitals"] = dict(struct.iter_unpack("<Ii", record[place + 4:place + 4 + 8 * rows]))
            frames.append(frame)
        if kind == 3:
            end = dict(zip(("ended", "lost", "lost_to_load", "stopped", "worlds_unread"), struct.unpack_from("<QQQIQ", record, 4)))
    return frames, end


def problems(frames, end, watched=True):
    """What is wrong with a recording, in words. Nothing is, when every hour of every world is there or counted as lost, and,
    where a hook watches the capitals, none changed without a mark."""
    wrong, last, hours, lost = [], None, 0, 0
    for frame in frames:
        lost += frame["lost_before"]
        hours += not frame["loaded"]
        if last and frame["world"] == last["world"]:
            if frame["hour"] - last["hour"] - 1 != frame["lost_before"]:
                wrong.append(f"hour {frame['hour']} follows {last['hour']}, with {frame['lost_before']} lost between them")
            if frame["campaign"] != last["campaign"]:
                wrong.append(f"hour {frame['hour']} belongs to another campaign")
        if frame["unmarked"] and watched:
            wrong.append(f"hour {frame['hour']} has {frame['unmarked']} capitals that changed and no hook told of")
        last = frame
    if end is None:
        wrong.append(NO_END)
    elif end["ended"] != hours + end["lost"] or lost > end["lost"]:
        wrong.append(f"{end['ended']} hours ended, {hours} are recorded and {end['lost']} counted as lost")
    if end and end["worlds_unread"]:
        wrong.append(f"{end['worlds_unread']} worlds couldn't be read when they came")
    return wrong


NO_END = "it has no end"


def cut_off(frames, end, last):
    """What is wrong with the recording of a game that quit with the hooks in place. It has no end, and that is all that may be
    missing: every hour is there, up to `last`, the one the game stood at."""
    wrong = [one for one in problems(frames, end) if one != NO_END]
    if not frames or frames[-1]["hour"] != last:
        wrong.append(f"its last hour is {frames[-1]['hour'] if frames else None}, and the game stood at {last}")
    if lost := sum(frame["lost_before"] for frame in frames):
        wrong.append(f"{lost} hours are lost between the others")
    return wrong


def with_stack(profile, stack, allowed):
    """Lays the mods of a stack into a user folder of ours: `dlc_load.json` and the descriptor of each mod, and none but ours. The mods themselves stay where they are, below the folder that the stacks lie in.
    A run with mods is for the user to allow, so whoever starts one says who did, and when."""
    if not (allowed or "").strip():
        raise Stop("a run with mods needs --allowed 'WHO, WHEN': the user allows game tests with plain saves only")
    stack = Path(stack).resolve()
    ours, enabled = stack.parents[1], json.loads((stack / "dlc_load.json").read_text(encoding="utf-8"))
    if not enabled["enabled_mods"]:
        raise Stop(f"{stack} enables no mod")
    (profile / "mod").mkdir(exist_ok=True)
    for name in enabled["enabled_mods"]:
        words = (stack / name).read_text(encoding="utf-8-sig")
        found = re.search(r'^\s*path\s*=\s*"([^"]+)"', words, re.M)
        folder = Path(found[1]).resolve() if found else None
        if not folder or ours not in folder.parents or not any(folder.iterdir()):
            raise Stop(f"{stack / name} leads to {folder}, which is no mod below {ours}")
        (profile / "mod" / Path(name).name).write_text(words, encoding="utf-8")
    (profile / "dlc_load.json").write_text(json.dumps(enabled), encoding="utf-8")
    return enabled["enabled_mods"]


def numbered(folder, name):
    """A new folder with the first number that is free: nothing old gets into a run, and no run writes over another."""
    for number in range(1, 1000):
        try:
            (path := folder / f"{name}{number:02}").mkdir(parents=True)
            return path
        except FileExistsError:
            continue
    raise SystemExit(f"{folder} is full")


class Kept:
    """A file of a session, open from when it was first seen: today's recorder deletes the files of a try that failed, and what
    they say is what we came for. Whoever deletes it is not kept from it."""

    def __init__(self, path, share=7, writing=False):
        import msvcrt
        k = windows()[0]
        handle = k.CreateFileW(str(path), 0xC0000000 if writing else 0x80000000, share, None, 3, 0x80, None)
        if handle in (None, w.HANDLE(-1).value):
            raise c.WinError(c.get_last_error())
        flags = (os.O_RDWR if writing else os.O_RDONLY) | os.O_BINARY
        self.file = open(msvcrt.open_osfhandle(handle, flags), "r+b" if writing else "rb", buffering=0)

    def text(self):
        self.file.seek(0)
        return self.file.read().decode("utf-8", "replace")


def is_ours_to_record(folder):
    """Whether the recorder in a folder of programs is the one written in Blood."""
    program = Path(folder) / RECORDER
    return program.is_file() and OF_BLOOD in program.read_bytes()


class Run:
    placeless = frozenset()  # hooks that hooks.def names without a place in this build
    essential = frozenset()
    last_flavour = "ship"
    HUNG_DUMP_S = 5
    HUNG_LIMIT_S = 120
    def __init__(self, asked):
        self.asked, self.made = asked, Path(asked.out).resolve()
        self.threads = getattr(asked, "thread_count", None)
        asked.game, asked.save, asked.profiles = (str(Path(path).resolve()) for path in (asked.game, asked.save, asked.profiles))
        self.out = numbered(Path(getattr(asked, "runs", None) or self.made).resolve(), "run")
        self.env = {name: value for name, value in os.environ.items() if not name.startswith("BATTLEPLAN_TRACE")}
        user = self.out / "user"
        user.mkdir()
        self.env |= {"LOCALAPPDATA": str(user), "APPDATA": str(user), "BATTLEPLAN_CACHE": str(user / "cache")}
        self.result, self.sessions, self.bad, self.not_shown = self.out / "result.txt", 0, 0, []
        self.game = self.clock = self.recorder = self.profile = self.first_paused = None
        self.kept, self.kept_session, self.known, self.known_session, self.intruder = {}, None, {}, None, None
        self.job, self.earlier, self.doing = ends_with_us(), [], "the first look at the game's file"
        self.late = False
        self.watchdog = threading.Timer(asked.limit * 60, self.give_up)
        self.watchdog.daemon = True
        self.watchdog.start()
        self.over = threading.Event()
        threading.Thread(target=self.watch_for_others, daemon=True).start()

    def give_up(self):
        self.late = True
        self.job.terminate()

    def say(self, line):
        print(line, flush=True)
        with open(self.result, "a", encoding="utf-8") as out:
            out.write(line + "\n")

    def expect(self, ok, what, stop=False):
        self.say(f"{'PASS' if ok else 'FAIL'} {what}")
        self.bad += not ok
        if not ok and stop:
            raise Stop(what)
        return ok

    def misses(self, what):
        """What this run couldn't show, though nothing was wrong. The last line repeats it."""
        self.say(f"NOT SHOWN {what}")
        self.not_shown.append(what)

    def start(self, command, *jobs, recorder_images=None, **options):
        """Starts a program in our job, so that Windows ends it and all it starts when this script ends, however that happens."""
        if self.late:
            raise Stop("the time is over")
        process = None
        try:
            process = subprocess.Popen(list(map(str, command)), creationflags=machine.CREATE_SUSPENDED, env=self.env, **options)
            for job in (self.job, *jobs):
                job.assign(int(process._handle))
            if recorder_images:
                if self.threads:
                    self.fence(process.pid, "recorder")
                recorder_images.starting(process.pid)
            if c.WinDLL("ntdll").NtResumeProcess(w.HANDLE(int(process._handle))):
                raise OSError("Windows doesn't let it run")
        except BaseException as why:
            if process:
                process.kill()
            if isinstance(why, OSError):
                raise Stop(f"{Path(str(command[0])).name} can't be started: {why}") from why
            raise
        return process

    def ask_program(self, *command, timeout=300):
        """Runs a program to its end. Answers its exit code, what it printed and what it complained about."""
        process = self.start(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
        try:
            said, complained = process.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            raise Stop(f"{Path(str(command[0])).name} {command[1]} takes more than {timeout} seconds") from None
        return process.returncode, said, complained

    def powershell(self, script, *arguments, timeout=600):
        code, said, complained = self.ask_program("powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", ROOT / "tools" / script, *arguments, timeout=timeout)
        if code:
            raise Stop(f"{script}: {said[-1500:]} {complained[-1500:]}")
        return said

    def programs(self, flavour):
        return self.made / f"bin_{flavour}"

    def cli(self, flavour):
        return self.programs(flavour) / identity.command(self.made, flavour)

    def tell_recorders(self, *flavours, own=False):
        """Which program records in each folder: by its maker, hash and version. `own`: a `ship` with today's recorder is refused. Until 26 December every
        run had that one in both arms, and its processor time was taken for ours."""
        for flavour in flavours:
            folder = self.programs(flavour)
            program, dll = folder / RECORDER, folder / "collector.dll"
            if not program.is_file():
                self.say(f"INFO {folder.name}: {self.cli(flavour).name} stands in for a recorder")
                continue
            ours = is_ours_to_record(folder)
            whose = "OURS (Blood)" if ours else "TODAY'S (Rust)"
            self.say(f"INFO {folder.name}: the recorder is {whose}, version {identity.version(program)}, SHA-256 {identity.digest(program)}; its DLL {identity.digest(dll)}")
            if own and flavour in ("ship", "last", "level", "today"):
                wanted = "today's" if flavour == "today" else "our own"
                self.expect(ours == (flavour != "today"), f"{folder.name} records with {wanted} recorder", stop=True)

    def stage(self):
        """A user folder of our own: the save, no mods, every DLC on, and settings that give the game a window without sound and
        nothing for Steam's cloud. The user's own folder is not even read."""
        saves = (self.profile or numbered(Path(self.asked.profiles), "run")) / "save games"
        self.profile = saves.parent
        saves.mkdir(exist_ok=True)
        for old in saves.iterdir():
            old.unlink()
        for name in ("settings.txt", "pdx_settings.txt"):
            shutil.copy(HERE / "user" / name, self.profile)
        (self.profile / "dlc_load.json").write_text(json.dumps(PLAIN), encoding="utf-8")
        for save in filter(None, (self.asked.save, self.asked.other_save)):
            shutil.copy(save, saves)

    def launch(self, observes=True):
        """A new game, straight into the save, paused. Before that a program of its own, beside the game in the same jobs, tries whether a
        thread can be raised there."""
        self.go_on()
        self.alone()
        raised = self.ask_program(sys.executable, "-c", RAISES)[1].strip()
        self.expect(raised == "15", f"a thread beside the game can be raised, as on a user's computer: {raised}", stop=True)
        self.stage()
        self.crashes = set((self.profile / "crashes").glob("*"))
        said = self.powershell("smoke.ps1", "-Action", "Launch", "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-ContinueLastSave",
                               "-ExpectedSave", Path(self.asked.save).name, "-Out", self.out, "-CaptureRoot", self.out, "-BinaryDirectory", self.programs("today"))
        known = re.search(r"GameId\s*:\s*(\d+)", said)
        if not known:
            raise Stop(f"the game didn't start: {said}")
        self.follow(int(known[1]), observes=observes)

    def fence(self, pid, name):
        mask = fence(pid, self.threads)
        self.expect(mask is not None and mask.bit_count() == self.threads,
                    f"the {name} has {self.threads} of the computer's threads: {mask or 0:#x}", stop=True)

    def follow(self, process, seconds=300, begins_running=False, observes=True):
        """The game that just started, until its campaign stands there paused and the computer plays every country. `begins_running`: a new
        campaign, which nobody has paused yet."""
        self.game = Game(process)
        self.played_session = self.game.session_id()
        self.expect(self.is_ours(self.game.process), "the game ends with this script, however that ends", stop=True)
        if getattr(self.asked, "raised", False):
            self.expect(self.game.raise_it(), "the game goes before our own work on this computer (--no-raised leaves it as it is)", stop=True)
        self.clock = self.start([self.cli("today"), "dev", "clock", "--pid", process], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        if not json.loads(self.clock.stdout.readline())["ready"]:
            raise Stop("the game's clock can't be read")
        self.wait(lambda: self.is_loaded() and self.hour() > MENU, seconds, "the campaign is there", may_hang=True)
        time.sleep(2)
        if not self.game.find_window():
            raise Stop("the game has no window")
        if begins_running:
            self.pause(True)
        self.expect(self.present()["paused"], "the save is loaded and paused", stop=True)
        if self.threads:
            self.fence(process, "game")
        if observes:
            self.observe()
        for _ in range(12):
            if self.present()["speed"] == TOP_SPEED:
                break
            self.game.key(PLUS if self.present()["speed"] < TOP_SPEED else MINUS)
            time.sleep(0.3)
        self.code = self.game.code()

    def who_plays(self):
        base = next(base for name, base, _ in self.game.modules() if name.lower() == "hoi4.exe")
        code, said, complained = self.ask_program(self.made / "parity_z4.exe", "players", self.asked.game, self.game.process, base)
        return Observing(said if code == 0 else complained)

    def type_word(self, word):
        """Into the game's console."""
        self.powershell("smoke.ps1", "-Action", "Console", "-Text", word, "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-GameId", self.game.process, "-CaptureRoot", self.out,
                        "-BinaryDirectory", self.programs("today"))

    def observe(self):
        """After every load, while the game is paused: the computer plays every country, or nothing more is done in this game."""
        now = let_the_computer_play(self.who_plays, self.type_word, self.game.key)
        if not now.alone:
            self.picture_of_trouble("players")
            raise Stop(f"the computer doesn't play every country, so no hour is played: {now.said}")
        self.say(f"PASS the computer plays every country: {now.said}")

    def is_ours(self, process):
        """Whether we started it, or something that we started. One that is gone meanwhile is nobody's."""
        k = windows()[0]
        handle, ours = k.OpenProcess(0x101000, False, process), w.BOOL()
        if not handle:
            return c.get_last_error() == 87
        found = k.WaitForSingleObject(handle, 0) == 0 or any(k.IsProcessInJob(handle, job.handle, c.byref(ours)) and ours.value for job in (self.job, *self.earlier))
        k.CloseHandle(handle)
        return found

    def go_on(self):
        """Nothing more is loaded into a game, and no further game is started, after the first surprise."""
        if self.bad:
            raise Stop("something was not as it must be, so nothing more is done")

    def alone(self):
        if found := [f"process {process}, {path}" for process, path in other_recorders() if not self.is_ours(process)]:
            raise Stop(f"another recorder runs and would attach to this game too: {'; '.join(found)}")

    def watch_for_others(self):
        """On a thread of its own, all the time: whether somebody started a recorder. The user's own BattlePlan would record our
        test campaign. Asking what a program does takes seconds, so only when there is one that wasn't there before, and never
        where somebody watches the game meanwhile."""
        harmless = set()
        while not self.over.wait(1):
            there = {process for process, name in machine.processes() or () if name in PROGRAMS}
            if new := {process for process in there - harmless if not self.is_ours(process)}:
                try:
                    self.alone()
                except (Stop, OSError, subprocess.SubprocessError) as why:
                    self.intruder = str(why)
                    return
                harmless |= new

    def now(self):
        """The game's own clock, or None where there is no campaign. It ends with the game."""
        try:
            self.clock.stdin.write("\n")
            self.clock.stdin.flush()
            line = self.clock.stdout.readline()
        except (OSError, ValueError):
            line = ""
        return json.loads(line)["clock"] if line else None

    def is_loaded(self):
        return bool((now := self.now()) and now.get("eye") and now["hour"] > 0)

    def hour(self):
        now = self.now()
        return now["hour"] if now else -1

    def part(self, at):
        try:
            return self.game.read(at, 4096)
        except OSError:
            return bytes(4096)

    def find_hour(self):
        """Where the game keeps its hour: the only place near the clock that follows it through three changes."""
        places, seen = None, []
        for _ in range(4):
            now = self.present()
            head = b"".join(self.part(now["game_state"] + 4096 * i) for i in range(4))
            here = {i for i in range(0, len(head) - 3, 4) if int.from_bytes(head[i:i + 4], "little", signed=True) == now["hour"]}
            places = here if places is None else places & here
            seen.append(f"{len(here)} places held hour {now['hour']}, and behind it the game stood at {self.present()['hour']}")
            self.play(1)
        if not places:
            raise Stop(f"the game's hour can't be found in its memory: {'; '.join(seen)}")
        self.at = self.present()["game_state"] + min(places)
        self.say(f"INFO the game's hour lies {min(places):#x} bytes into its state ({len(places)} places follow it)")
        return self.at

    def new_crashes(self):
        return [one.name for one in set((self.profile / "crashes").glob("*")) - self.crashes]

    def look_at_game(self, what):
        """Every reason to stop at once, by its own name, before anybody wonders why a key or a clock doesn't answer."""
        if new := self.new_crashes():
            raise Stop(f"the game left a crash folder: {', '.join(new)}, before {what}")
        if not self.game.running():
            raise Stop(f"the game is gone, with exit code {self.game.exit_code():#x}, before {what}")
        if self.intruder:
            raise Stop(self.intruder)

    def present(self):
        """The clock of a campaign that must be there."""
        if now := self.now():
            return now
        self.look_at_game("the next reading of its clock")
        raise Stop("the game shows no campaign")

    def plays_on(self, stood):
        """Whether the game's hour goes on from `stood`. A window that doesn't answer is no thread that stands: on a computer without memory the game played 15 hours a second
        and answered no message for 10 s, and a dump of it shows its thread at the collector's gate, where it is for a moment at every hour (26 December, base2/run02)."""
        until = time.monotonic() + self.HUNG_DUMP_S
        while stood > 0 and time.monotonic() < until:
            if (hour := self.hour()) > stood:
                return hour
            time.sleep(0.05)
        return None

    def inspect_hung_dump(self, dump):
        return inspect_dump(dump, getattr(self.asked, "cdb", None))

    def wait(self, until, seconds, what, may_hang=False):
        """Waits, and looks for every reason to stop meanwhile. `may_hang`: a load keeps the window from answering. What we wait for may
        be the end of the game, and may come just before we look whether it is well."""
        end, hung, dumped = time.monotonic() + seconds, None, False
        while not until():
            self.keep()
            try:
                self.look_at_game(what)
            except Stop:
                if until():
                    return
                raise
            if self.game.hangs():
                hung = hung or time.monotonic()
                elapsed = time.monotonic() - hung
                if not may_hang and elapsed > self.HUNG_DUMP_S and not dumped:
                    dumped = True
                    dump = self.out / f"hung-{int(time.monotonic() * 1000)}.dmp"
                    stood = self.hour()
                    self.game.dump(dump)
                    count, in_ours, top, why = self.inspect_hung_dump(dump)
                    if why:
                        self.say(f"LOOK the game's window didn't answer for {self.HUNG_DUMP_S} s ({dump.name}); {why}")
                        raise Stop(f"the game's window doesn't answer, before {what}")
                    if in_ours:
                        self.say(f"LOOK {len(in_ours)} of {count} threads stand in our collector ({dump.name}):\n{in_ours[0]}")
                        if hour := self.plays_on(stood):
                            self.say(f"LOOK the window doesn't answer, but the game plays on, from hour {stood} to {hour}: nothing holds it")
                            continue
                        raise Stop(f"the game's window doesn't answer (a thread of the game stands in our collector), before {what}")
                    self.say(f"LOOK the game's window didn't answer for {self.HUNG_DUMP_S} s ({dump.name}), {count} threads, 0 of the game's in our code; first thread: {', '.join(top[:8]) or 'no frames'}")
                elif not may_hang and elapsed > self.HUNG_LIMIT_S:
                    raise Stop(f"the game's window doesn't answer after {self.HUNG_LIMIT_S} s, before {what}")
            else:
                hung, dumped = None, False
            if time.monotonic() > end:
                self.picture_of_trouble("stuck")
                raise Stop(f"after {seconds} seconds not yet: {what}")
            time.sleep(0.05)

    def pause(self, paused):
        """Presses the key again only when the game has had time to take it: on a full computer it may take it late, and a second one behind it
        would undo it."""
        for _ in range(8):
            self.look_at_game("it took the pause key")
            if (now := self.now()) and bool(now["paused"]) == paused:
                return
            self.game.key(SPACE)
            until = time.monotonic() + 5
            while time.monotonic() < until and not ((now := self.now()) and bool(now["paused"]) == paused):
                time.sleep(0.02)
        self.picture_of_trouble("pause")
        raise Stop("the game didn't take the pause key: look at the picture for a window that is in the way")

    def play(self, hours, then_pause=True):
        first = self.present()["hour"]
        self.pause(False)
        self.wait(lambda: self.hour() >= first + hours, 60 + 4 * hours, f"{hours} hours are played")
        if then_pause:
            self.pause(True)
            time.sleep(1)

    def goes_on(self, after):
        """The game plays some hours and is watched for some seconds. A thread that comes back into code which is gone, or a place
        that wasn't put back right, doesn't show before the game plays on."""
        self.play(6)
        until = time.monotonic() + 7
        self.wait(lambda: time.monotonic() >= until, 60, f"it stood still for some seconds {after}")
        self.expect(self.game.running() and not self.game.hangs() and not self.new_crashes(), f"the game plays on {after}, its window answers, and it left no crash folder", stop=True)

    def picture(self, name):
        path = self.out / f"{name}.png"
        self.powershell("smoke.ps1", "-Action", "Screenshot", "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-GameId", self.game.process,
                        "-Out", path, "-CaptureRoot", self.out, "-BinaryDirectory", self.programs("today"))
        return path

    def picture_of_trouble(self, name):
        """The reason to stop is told in any case, with a picture or without."""
        try:
            self.say(f"LOOK {self.picture(name)}")
        except (Stop, OSError) as why:
            self.say(f"INFO there is no picture of it: {why}")

    def ask(self, name, words, until, seconds=900):
        """Something in the game's own windows: by the given clicks, or by whoever sits there."""
        points = json.loads(Path(self.asked.clicks).read_text(encoding="utf-8")).get(name) if self.asked.clicks else None
        self.say(f"DO {words}{' (by the given clicks)' if points else ''}")
        for x, y in points or ():
            self.powershell("smoke.ps1", "-Action", "Click", "-GameExe", self.asked.game, "-UserDirectory", self.profile, "-GameId", self.game.process,
                            "-X", x, "-Y", y, "-CaptureRoot", self.out, "-BinaryDirectory", self.programs("today"))
            time.sleep(1.5)
        self.wait(until, seconds, words, may_hang=True)

    def load(self, name, words):
        before = (self.now() or {}).get("play_session_started_at")
        self.ask(name, words, lambda: self.is_loaded() and self.present()["play_session_started_at"] != before)
        time.sleep(3)
        self.pause(True)
        self.observe()

    def to_menu(self):
        self.ask("menu", "leave the campaign for the main menu", lambda: not self.is_loaded())

    def quit(self, what):
        self.clock.stdin.close()
        self.ask("quit", "quit the game from its own menu", lambda: not self.game.running())
        self.expect(self.game.exit_code() == 0, f"the game quits by itself {what}: exit code {self.game.exit_code()}")
        time.sleep(3)
        self.expect(not self.new_crashes(), f"and leaves no crash folder: {', '.join(self.new_crashes()) or 'none'}", stop=True)
        self.game = None

    def attach(self, flavour, fault=None, name=None, may_hang=False, into=None, replacing=False):
        """Whether the collector records. When its first try failed the recorder is ended at once: it would try again for as long
        as the game runs, `--once` or not, and load the DLL into the same game each time. `into`: the folder of an earlier session, whose
        recording may go on. `replacing`: the recorder died. Wait for a new hour from the resident DLL or its successor."""
        self.go_on()
        self.alone()
        self.last_flavour = flavour
        self.sessions += 1
        self.folder, self.kept, self.kept_session, self.known = into or self.out / "sessions" / f"{self.sessions:02} {name or flavour}", {}, None, {}
        self.folder.mkdir(parents=True, exist_ok=into is not None)
        earlier = {one.name for one in (self.folder / "sessions").glob("*-*")}
        # A dead recorder can leave both "recording" and a full day in its status.
        # Take the baseline before the heir starts and wait for a new written hour.
        inherited = self.status().get("hours", 0) if replacing else None
        if replacing:
            self.say(f"INFO replacement starts with {inherited} written hours in {self.session().name}")
        command = [self.cli(flavour), "dev", "record", "--once", "--out", self.folder, "--user-dir", self.profile, "--cache-dir", self.out / "user" / "cache"]
        self.recorder_job = machine.OwnedJob()
        images = identity.Images(self, flavour)
        if fault:
            command.extend(["--alloc-fault", fault])
        self.say(f"COMMAND {self.folder.name} {subprocess.list2cmdline(list(map(str, command)))}")
        with open(self.folder / "recorder.log", "wb") as log:
            self.recorder = self.start(command, self.recorder_job, recorder_images=images, stdout=log, stderr=subprocess.STDOUT)
        self.wait(lambda: self.recorder.poll() is not None or self.failed_tries() or self.is_recording(earlier, inherited), 420,
                  "the replacement writes new hours" if replacing else "the collector records", may_hang)
        if self.recorder.poll() is None:
            if replacing:
                self.replacement_hour = self.present()["hour"]
            takeover = TAKES_OVER in self.log() and self.session().name in earlier
            collector = images.attached(not self.failed_tries(), takeover)
        if self.failed_tries():
            self.keep()
            self.keep_for_later()
            self.recorder_job.terminate()
            self.recorder.wait(60)
        if self.recorder.poll() is not None:
            return False
        if collector == "Rust" or (collector == "stand-in" and flavour == "today"):
            for family, tries, total, longest in re.findall(r" publication (\S+) attempts=(\d+) total_hold_ns=(\d+) longest_hold_ns=(\d+)", self.told("progress")):
                self.say(f"INFO today's collector: the game stood still for {int(longest) / 1e6:.2f} ms at the longest, {int(total) / 1e6:.2f} ms in all, in {tries} stops ({family})")
        else:
            self.stood("hooks_placed", "while we placed the hooks")
        return True

    def is_recording(self, earlier, inherited=None):
        """In a session of its own, or in one that a recorder left behind and this one says it has taken over."""
        log = self.log()
        status = self.status()
        session = self.session().name
        if inherited is not None or ENDS_LEFT in log:
            if not is_replaced_recording(log, session, status.get("state"), earlier):
                return False
            return inherited is None or status.get("hours", 0) > (inherited if session in earlier else 0)
        return status.get("state") == "recording" and (session not in earlier or TAKES_OVER in log)

    def log(self):
        return (self.folder / "recorder.log").read_text(encoding="utf-8", errors="replace")

    def failed_tries(self):
        return re.findall(r"Nothing is being recorded yet: (.*)\. Trying again in \d+ s", self.log())

    def session(self):
        found = sorted((self.folder / "sessions").glob("*-*"), key=lambda one: (one.stat().st_ctime_ns, [int(part) if part.isdigit() else part for part in re.split(r"(\d+)", one.name)]))
        return found[-1] if found else self.folder

    def keep(self):
        """Opens the files that a failed try would take with it, as soon as they are there."""
        if self.recorder:
            now = self.session()
            if now != self.kept_session:
                for kept in self.kept.values():
                    with contextlib.suppress(OSError):
                        kept.file.close()
                self.kept, self.kept_session = {}, now
            for name in ("progress", "bin/collector.error.txt", "bin/collector.resident.txt"):
                if name not in self.kept:
                    with contextlib.suppress(OSError):
                        self.kept[name] = Kept(now / name)

    def status(self):
        """The last one that could be read: it is replaced once a second, and goes with a failed try."""
        session = self.session()
        if self.known_session != session:
            self.known_session, self.known = session, {}
        with contextlib.suppress(OSError, ValueError):
            self.known = json.loads((session / "status.json").read_text(encoding="utf-8"))
        return self.known

    def told(self, name):
        self.keep()
        if name in self.kept:
            return self.kept[name].text()
        path = self.session() / name
        return path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""

    def complaint(self):
        """Why the collector left: its own words, or what the recorder passed on of them."""
        return self.told("bin/collector.error.txt").strip() or "; ".join(self.failed_tries())

    def keep_for_later(self):
        """What the session said, where today's recorder doesn't clear it away."""
        for name, kept in self.kept.items():
            (self.folder / f"kept {Path(name).name}").write_text(kept.text(), encoding="utf-8")

    def records(self):
        path = self.session() / "small.records"
        return small_records(path.read_bytes()) if path.is_file() else ([], None)

    def detach(self, flavour="ship"):
        self.ask_program(self.cli(flavour), "dev", "detach", "--out", self.folder, timeout=900)

    def stood(self, what, words):
        """How long the game stood still for us. Nothing that a user would notice."""
        if not (said := stops(self.told("progress"), what)):
            self.expect(False, f"the collector says how long the game stood {words}")
            return
        count, total, longest, let_go, longest_let_go = said
        self.expect(longest <= LONGEST_STOP_US, f"the game stood still {words} for {longest / 1000:.2f} ms at the longest, {total / 1000:.2f} ms in all, in {count} stops, {let_go} of them let go unfinished")
        if longest_let_go > LONGEST_STOP_US:
            self.misses(f"the game never stands longer than {LONGEST_STOP_US / 1000:.0f} ms: this computer is so full that a stop {words} was let go unfinished only after {longest_let_go / 1000:.2f} ms")
        elif let_go:
            self.say(f"INFO a stop that was let go unfinished took {longest_let_go / 1000:.2f} ms at the longest")

    def left(self, complains=False):
        """The recorder has ended, our DLL is gone, and the game has all of its own code back."""
        self.wait(lambda: self.recorder.poll() is not None, 180, "the recorder has ended behind the collector")
        self.keep_for_later()
        status, completed = self.status(), json.loads(self.told("completed.json") or "{}")
        self.expect(not any(name.lower() == "collector.dll" for name, *_ in self.game.modules()), "the DLL has left the game", stop=True)
        self.expect(not (different := changes(self.code, self.game.code())), f"every byte of the game's code is its own: {different[:5] or 'all equal'}", stop=True)
        if not complains:
            said = [issue for issue in completed.get("issues", ["no completed.json"]) if NO_JOURNAL not in issue]
            self.expect(status.get("state") == "detached" and status.get("drain_complete") and not said, f"detached, and today's recorder misses only its journal: {said or status.get('state')}")
        self.expect("collector may still be loaded" not in self.log(), "the recorder saw it leave too")
        if " hooks_taken_out " in self.told("progress"):
            self.stood("hooks_taken_out", "while we took the hooks out")
        at = dict(reversed(line.split(" ", 1)) for line in self.told("progress").splitlines())
        if "ready" in at and "done" in at:
            self.say(f"INFO attach {int(at['ready']) - int(at['attach_started'])} ms, detach {int(at['done']) - int(at['detach_requested'])} ms")
        capture = status.get("capture", {})
        self.say(f"INFO exceptions of the game while hooks stood: {status.get('cpp_exceptions')} of C++, {status.get('all_exceptions')} in all; captures beside the game {capture.get('beside')}, "
                 f"holding it {capture.get('held')}; the longest a writer waited {(capture.get('writer_wait_max_ns') or 0) / 1e6:.2f} ms; hooked calls {status.get('hook_calls')}")
        if not complains:
            looks, refused = status.get("looks") or {}, status.get("looks_unread")
            self.expect(refused is not None and not any(refused), f"what the reader looks at for itself could be read every time, and the last status says so: {looks}, unread {refused}")
        out = status.get("failed_hook_families") or []
        expected_unread = None if self.last_flavour == "few" else frozenset()
        categorized, wrong = judge_failed_families(out, self.with_hooks, self.essential, self.placeless, expected_unread=expected_unread, expected_disabled=frozenset())
        unread, disabled, empty, placeless = categorized["unread"], categorized["disabled"], categorized["empty"], categorized["placeless"]
        for some, why in ((unread, "nobody reads them yet"), (disabled, "this recording leaves them out"),
                          (empty, "this build has no hook of theirs"), (placeless, "this build has no place for their hooks, which hooks.def says, and what they tell is watched elsewhere")):
            if some:
                self.say(f"INFO {len(some)} families stay out of the game, because {why}: {', '.join(family['family'] for family in some)}")
        if wrong:
            self.expect(False, f"every family could be hooked: {json.dumps(wrong)}")
        if not complains and self.last_flavour != "few":
            if stage_errors := judge_hour_stages(status, required_stages=SHIP_HOUR_STAGES):
                self.expect(False, f"every recording stage ran: {'; '.join(stage_errors)}")

    def hooked(self, flavour):
        """While the hooks stand, exactly their places differ. A family that can't be placed stays out by name."""
        refused = {name for family in (self.status() or {}).get("failed_hook_families") or [] for name in family["site"].split(", ") if name}
        known = {name: place for name, place in self.sites.items() if (name in ("batch", "hourly") if flavour == "few" else name not in refused)}
        good, why = only_there(changes(self.code, self.game.code()), known.values())
        self.expect(good, f"the places of {len(known)} hooks differ and nothing else, {len(refused) if flavour != 'few' else 0} stay out by name: {why}", stop=True)

    def judged(self, hours, stopped=False, watched=True):
        """The hours of the session that just ended."""
        frames, end = self.records()
        wrong = problems(frames, end, watched)
        self.expect(not wrong, f"each hour once or counted as lost: {'; '.join(wrong[:5]) or 'yes'}")
        if late := [frame["hour"] for frame in frames if frame["late"]]:
            self.say(f"INFO {len(late)} hours say that the game went on before they were read, because a writer on another thread didn't come out: {late[:10]}{' ..' if len(late) > 10 else ''}")
        played = [frame for frame in frames if not frame["loaded"]]
        if stopped:
            return frames, end
        self.expect(len(played) >= hours and end and end["lost"] <= 1 and end["stopped"] == 0 and not any(frame["lost_before"] for frame in frames), f"{len(played)} hours of {hours} asked for, none lost between them: {end}")
        if end and end["lost"]:
            self.misses("the hour that was under way when we left was read too: it is lost, by count")
        if watched:
            moved = sum(len(frame["capitals"]) for frame in frames[1:] if not frame["loaded"])
            calls = self.status().get("hook_timing", {}).get("families", {}).get("political_status_changes", {}).get("calls", 0)
            if moved:
                self.expect(calls > 0, f"{moved} capitals changed, each with a mark, in {calls} calls of the function we hook")
            else:
                self.misses(f"a capital that changes has a mark: none changed here ({calls} calls). Take a save with more war")
        return frames, end

    def b1(self):
        self.say("== B1: look, and touch nothing")
        hour = self.present()["hour"]
        self.expect(not self.attach("rehearsal", "look:100"), "asked only to look, it leaves by itself", stop=True)
        why, progress = self.complaint(), self.told("progress")
        self.expect(f"looked on only, as asked: 0 of {len(self.sites)} sites" in why, f"every site is as expected in the running game: {why}", stop=True)
        for name, place in self.sites.items():
            self.expect(f" look {name} {place:#x}\n" in progress, f"{name} lies at {place:#x}, as in the game's file")
        read = [line for line in progress.splitlines() if " clock " in line]
        self.expect(len(read) == 100 and all(line.endswith(f" clock {hour}") for line in read), f"{len(read)} readings of the clock say hour {hour}, as today's app does: {date_of(hour)}")
        self.expect(len(self.failed_tries()) <= 1, "the recorder was ended before it tried again")
        self.left(complains=True)
        self.say(f"LOOK {self.picture('date')}: the game's screen must show {date_of(hour)}")

    def b2(self):
        for flavour in ("few", "ship"):
            self.say(f"== B2: hooks in the paused game, {'the batch and the hour' if flavour == 'few' else 'all'}")
            hour = self.present()["hour"]
            self.expect(self.attach(flavour), "it records", stop=True)
            self.hooked(flavour)
            time.sleep(3)
            self.detach()
            self.left()
            frames, end = self.records()
            self.expect(self.present()["hour"] == hour and self.present()["paused"], "the game is still paused at the same hour")
            self.expect(len(frames) == 1 and frames[0]["loaded"] and frames[0]["hour"] == hour and end and not end["worlds_unread"], f"the paused world was read once: {len(frames)} frames, {end}")
            self.first_paused = self.first_paused or (frames[0] if frames else None)
            self.goes_on("without our hooks")

    def b3(self, flavour="ship", days=None):
        days = days or self.asked.days
        self.say(f"== B3: {days} days, hooks of `{flavour}`")
        self.expect(self.attach(flavour), "it records", stop=True)
        self.play(days * DAY, then_pause=False)
        self.detach()
        self.left()
        self.judged(days * DAY, watched=flavour != "few")
        self.goes_on("without our hooks")
        return self.game.counts()

    def b4(self):
        self.say("== B4: four times more in the same process")
        counts = [self.b3() for _ in range(4)]
        self.say(f"INFO after each: {counts}")
        first, last = counts[0], counts[-1]
        self.expect(last["threads"] <= first["threads"] + 2 and last["handles"] <= first["handles"] + 20, f"no thread and no handle stays: {first} then {last}")
        self.expect(last["private MiB"] <= first["private MiB"] + 64, "no memory stays, as far as the game's own growth lets one tell")

    def b5(self):
        self.say("== B5: other worlds while the hooks stand")
        self.expect(self.attach("ship", name="loads"), "it records", stop=True)
        self.play(DAY)
        self.load("load other", f"load {Path(self.asked.other_save).name} over the campaign menu")
        other = self.present()["hour"]
        self.play(DAY)
        self.to_menu()
        time.sleep(3)
        self.load("load first", f"load {Path(self.asked.save).name} from the main menu")
        again = self.present()["hour"]
        self.play(DAY)
        self.to_menu()
        self.detach()
        self.left()
        frames, end = self.records()
        wrong = problems(frames, end)
        self.expect(not wrong, f"each hour once or counted as lost: {'; '.join(wrong[:5]) or 'yes'}")
        worlds = {}
        for frame in frames:
            worlds.setdefault(frame["world"], []).append(frame)
        played = [found for found in worlds.values() if len(found) >= DAY]
        self.expect(len(played) == 3 and played[1][0]["hour"] in (other, other + 1) and played[2][0]["hour"] in (again, again + 1), f"three worlds, each from its own hour: {[(found[0]['hour'], len(found)) for found in worlds.values()]}")
        self.expect(all(len(found[0]["capitals"]) > 50 for found in played), f"each world was read whole at its first hour, nothing carried over: {[len(found[0]['capitals']) for found in played]}")
        self.expect(len({found[0]["campaign"] for found in played[::2]}) == 1, "the first campaign has its own name again")
        self.say(f"INFO hours lost to a load: {end and end['lost_to_load']}")

    def b6(self):
        self.say("== B6: the game quits with the hooks in place")
        first = self.present()["hour"]
        self.expect(self.attach("ship", name="quit"), "it records", stop=True)
        self.play(DAY)
        last = self.present()["hour"]
        self.quit("with the hooks in place")
        self.recorder.wait(180)
        frames, end = self.records()
        wrong = cut_off(frames, end, last)
        self.expect(not wrong and len([frame for frame in frames if not frame["loaded"]]) == last - first, f"each of the {last - first} hours until then is in the file, once: {'; '.join(wrong[:5]) or 'yes'}")

    def b7(self):
        from z4_recordings import audit
        self.say("== B7: today's collector, from the same paused save")
        hour = self.present()["hour"]
        if not self.first_paused:
            self.expect(self.attach("ship", name="paused"), "ours records", stop=True)
            time.sleep(3)
            self.detach()
            self.left()
            self.first_paused = self.records()[0][0]
        self.expect(self.attach("today"), "today's collector records", stop=True)
        time.sleep(self.asked.patience)
        self.play(DAY)
        self.detach("today")
        self.wait(lambda: self.recorder.poll() is not None, 600, "today's recorder has made its recording")
        made = list(self.folder.glob("*.battleplan"))
        self.expect(len(made) == 1, f"it made a recording: {[one.name for one in made]}", stop=True)
        info = json.loads(self.ask_program(self.cli("today"), "recording", "info", made[0])[1])["result"]
        audited = audit(self.made / "parity_z4.exe", made[0], self.say, self.ask_program)
        self.expect(len(audited) == 1 and audited[0].first == hour and audited[0].last >= hour + DAY
                    and audited[0].world.campaign == info["campaign"]["id"], f"the day in the recording: {audited}")
        ours = self.first_paused
        self.expect(ours["campaign"] == info["campaign"]["id"], f"the same campaign: {ours['campaign']} and {info['campaign']['id']}")
        self.expect(ours["hour"] == hour == info["span"]["first"]["hour"], f"the same first hour: {ours['hour']}, {info['span']['first']}")
        self.expect(date_of(hour) == info["span"]["first"]["date"], f"and the same date: {date_of(hour)}")
        _, listed, complained = self.ask_program(self.made / "parity_z4.exe", "capitals", made[0], hour)
        theirs = dict(tuple(map(int, line.split())) for line in listed.splitlines())
        mine = ours["capitals"]
        wrong = {country: (mine.get(country), theirs.get(country)) for country in mine.keys() | theirs.keys() if mine.get(country) != theirs.get(country)}
        self.expect(len(theirs) > 50 and not wrong, f"the capitals of {len(theirs)} countries are the same: {dict(list(wrong.items())[:8]) or 'every one'} {complained.strip()}")

    def b8(self):
        self.say("== B8: a trap of ours in the reading of the 50th hour")
        first = self.present()["hour"]
        self.expect(self.attach("rehearsal", "hour:50", name="trap"), "it records", stop=True)
        self.play(5 * DAY)
        self.expect(self.present()["hour"] >= first + 5 * DAY, "the game plays on")
        said = self.status().get("worker_panic") or ""
        self.expect("reading an hour" in said and "trap" in said and not self.status().get("error"), f"the status says where, and the recording goes on: {said or 'it names no trap'}")
        self.detach()
        self.left()
        frames, end = self.judged(0, stopped=True)
        last = frames[-1]["hour"] - first if frames else None
        self.expect(last is not None and last >= 5 * DAY - 1 and end and end["stopped"] == 0 and end["lost"] == 1, f"one hour is lost, and all others are recorded: the last is number {last}, {end}")

    def b9(self):
        self.say("== B9: the collector comes while the game saves, and while it loads")
        saves = self.profile / "save games"
        before = {one.name: one.stat().st_mtime_ns for one in saves.iterdir()}
        self.ask("save", "save the game under a new name", lambda: any(before.get(one.name) != one.stat().st_mtime_ns for one in list(saves.iterdir())))
        for how in ("into a save", "into a load"):
            if how == "into a load":
                signal = self.present()["play_session_started_at"]
                self.ask("load other", f"load {Path(self.asked.other_save).name}: the collector comes as soon as that begins", lambda: not self.is_loaded() or self.present()["play_session_started_at"] != signal)
            self.expect(self.attach("ship", name=how, may_hang=True), f"it records, though it came {how}", stop=True)
            self.wait(self.is_loaded, 300, "the campaign is there", may_hang=True)
            time.sleep(3)
            self.pause(True)
            self.observe()
            self.play(DAY)
            self.detach()
            self.left()
            self.judged(DAY - 1)
            self.goes_on("without our hooks")

    def play_all(self, steps):
        code, listed, complained = self.ask_program(self.made / "parity_z4.exe", "sites", self.asked.game, self.made / "hooks.def", timeout=900)
        self.sites = places_in(listed)
        table = (self.made / "hooks.def").read_text(encoding="utf-8")
        self.expect(not (hidden := commented_hooks_in(table)), f"hooks.def hides no hook behind a comment: {hidden[:3] or 'none'}", stop=True)
        ours, self.with_hooks, self.essential = names_in(table), families_in(table), essential_families_in(table)
        self.expect(code == 0 and set(self.sites) == ours - absent_in(listed), f"every hook of ours has its place in the game's file: {complained.strip() or len(self.sites)} {sorted(ours ^ set(self.sites))[:5]}", stop=True)
        for together in (("B1", "B2", "B3", "B4", "B5"), ("B6",), ("B7",), ("B8",), ("B9",)):
            wanted = [step for step in together if step in steps]
            if not wanted:
                continue
            self.doing = f"starting the game for {', '.join(wanted)}"
            self.launch()
            for step in wanted:
                self.doing = step
                self.go_on()
                if step == "B3":
                    self.b3("few", 1)
                getattr(self, step.lower())()
            self.go_on()
            self.doing = f"ending the game of {', '.join(wanted)}"
            if self.game and "B5" in wanted:
                self.quit("after a detach")
            elif self.game:
                self.goes_on("before we end it")
            self.end()

    def end(self):
        """Ends all that we started, and whatever that started: the game, the recorder, the clock, and a crash reporter's window. What is
        started from now on lies in a job of its own. Windows refuses a job whose programs were ended the next one for a while, though it says
        that it is empty: half a second with small programs, longer with the game (the run of 25 December ended there). And one that has held
        programs takes none any more once somebody has put this script into another job."""
        self.earlier.append(self.job)
        self.job = ends_with_us()
        self.earlier[-1].terminate()
        if not self.earlier[-1].wait_empty(60):
            self.say(f"INFO {self.earlier[-1].active()} of the programs we started are still there")
        self.game = self.clock = self.recorder = None


def judge_build(z4, flavour, dll):
    """The very file that goes into the game: made for any processor, nobody can make it fail unless it is there for that, and
    loaded into a program that isn't the game it refuses and leaves."""
    ok = z4.says(not z4.wide_instructions(dll), f"{flavour}: it has no instruction that needs AVX but those that keep the game's own registers")
    if flavour != "ship-rehearsal":
        ok &= z4.is_harmless(dll, flavour)
    return z4.leaves_a_stranger(dll, flavour) and ok


def build(asked):
    """The three DLLs and the site program, below OUT, each DLL looked at when it is there."""
    import run as z4
    out = Path(asked.out).resolve()
    if out.exists() and any(out.iterdir()):
        raise SystemExit(f"{out} is not empty. Each build has a folder of its own, so that nothing old gets into it.")
    z4.WORK = out / "work"
    (z4.WORK / "runs").mkdir(parents=True, exist_ok=True)
    source = Path(asked.programs)
    ship = identity.ship_programs(asked)
    for name in (*PROGRAMS, "collector.dll"):
        if not (source / name).is_file():
            raise SystemExit(f"{source} has no {name}")
    if not z4.build_host():
        return False
    ok = True
    for name, flavour in FLAVOURS.items():
        # A longer name takes the compiler's own files beyond the 260 letters that Windows allows a path: `rejected emit: I/O errno 2`.
        to = z4.sources(name)
        z4.stage(flavour, to)
        folder, log = out / f"bin_{name}", z4.WORK / f"{flavour}.log"
        folder.mkdir(parents=True, exist_ok=True)
        identity.stage(ship, folder, asked.rust_programs)
        log.unlink(missing_ok=True)
        if not z4.compile_dll(to, folder / "collector.dll", log, BLOOD_CPU="generic"):
            return z4.failed(f"building {flavour}", log)
        if flavour == "ship":
            shutil.copy(to / "pkg" / "collector" / "native" / "hooks.def", out / "hooks.def")
        ok &= judge_build(z4, flavour, folder / "collector.dll")
        digest = hashlib.sha256((folder / "collector.dll").read_bytes()).hexdigest()
        print(f"{folder}: the DLL of `{flavour}`, SHA-256 {digest}", flush=True)
    shutil.copytree(source, out / "bin_today", dirs_exist_ok=True, ignore=lambda _, names: [name for name in names if name not in (*PROGRAMS, "collector.dll")])
    identity.save(out, asked.rust_programs, [*FLAVOURS, "today"])
    log = z4.WORK / "parity_z4.log"
    log.unlink(missing_ok=True)
    command = ["build", "parity_z4.main", "--dev", "-o", str(out / "parity_z4.exe")]
    return (z4.compiler(command, log, z4.TREE) == 0 or z4.failed("building the site program", log)) and ok


def play(asked):
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python tools/blood.py ticket game --why ... -- python parity/Z4/game.py run ...")
    names = {step.upper(): step for step in STEPS}
    steps = [names.get(step.strip().upper(), step) for step in asked.steps.split(",")] if asked.steps else STEPS
    if unknown := set(steps) - set(STEPS):
        raise SystemExit(f"There is no step {', '.join(sorted(unknown))}.")
    if {"B5", "B9"} & set(steps) and not asked.other_save:
        raise SystemExit("B5 and B9 load another save: name it with --other-save, or leave them out with --steps.")
    if "-" in str(Path(asked.profiles).resolve()):
        raise SystemExit("The game splits its arguments at hyphens: name a folder without one for --profiles.")
    run = Run(asked)
    try:
        run.tell_recorders("ship", "today")
        run.play_all(steps)
    except Exception as why:
        run.bad += 1
        run.say(f"STOP {f'after {asked.limit} minutes everything we started was ended' if run.late else why if isinstance(why, Stop) else repr(why)} (in: {run.doing})")
        run.say("Look at the session folder, the dump and the pictures before anything is tried again.")
        with contextlib.suppress(OSError):
            if run.game and run.game.running():
                run.game.dump(run.out / "game.dmp")
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()
    result = Outcome.FAIL if run.bad else Outcome.NOT_SHOWN if run.not_shown else Outcome.PASS
    run.say(f"{result.label} {', '.join(steps)}. {run.bad} failed, {len(run.not_shown)} not shown. {run.result}")
    return result


def check(_=None):
    """All that needs no game: the readings of our file, what counts as wrong in it, dates, and the reading of a process."""
    def packed(*records):
        return b"".join(struct.pack("<II", len(one), len(one) ^ 0xFFFFFFFF) + one + struct.pack("<I", binascii.crc32(one)) for one in records)

    def frame(hour, lost=0, world=1, loaded=0, unmarked=0, campaign=b"c-1", rows=((1, 5),)):
        return struct.pack("<IiQqiIQQIIIIQI", 2, hour, 7, -3, 4, 0, lost, world, 1, loaded, 0, 1, unmarked, len(campaign)) + campaign + struct.pack("<I", len(rows)) + b"".join(struct.pack("<Ii", *row) for row in rows)

    def end(ended, lost, unread=0):
        return struct.pack("<IQQQIQ", 3, ended, lost, 0, 0, unread)

    good = packed(struct.pack("<IQ", 1, 9), frame(100, loaded=1), frame(101), frame(104, lost=2, rows=()), frame(50, world=2, campaign=b"c-2"), end(5, 2))
    frames, last = small_records(good)
    cases = [
        ("a whole recording is read", [one["hour"] for one in frames] == [100, 101, 104, 50] and frames[0]["capitals"] == {1: 5} and frames[3]["campaign"] == "c-2" and last["lost"] == 2),
        ("nothing is wrong with it", problems(frames, last) == []),
        ("an hour that is missing is wrong", problems(*small_records(packed(frame(1), frame(3), end(2, 0)))) != []),
        ("an hour that is there twice is wrong", problems(*small_records(packed(frame(1), frame(1), end(2, 0)))) != []),
        ("a change without a mark is wrong", problems(*small_records(packed(frame(1), frame(2, unmarked=1), end(2, 0)))) != []),
        ("a change that no hook watches isn't", problems(*small_records(packed(frame(1), frame(2, unmarked=1), end(2, 0))), watched=False) == []),
        ("another campaign in the same world is wrong", problems(*small_records(packed(frame(1), frame(2, campaign=b"c-2"), end(2, 0)))) != []),
        ("an hour that nobody counted is wrong", problems(*small_records(packed(frame(1), frame(2), end(3, 0)))) != []),
        ("a world that nobody could read is wrong", problems(*small_records(packed(frame(1), end(1, 0, unread=1)))) != []),
        ("a recording without an end is wrong", problems(*small_records(packed(frame(1)))) != []),
        ("a game that quit may leave it without its end", cut_off(*small_records(packed(frame(1), frame(2))), 2) == []),
        ("but with every hour until then", all(cut_off(*small_records(packed(*made)), 4) != [] for made in ((frame(1), frame(2), frame(3)), (frame(1), frame(3), frame(4)), (frame(1), frame(4, lost=2)), (frame(1), frame(1), frame(2), frame(3), frame(4)), ()))),
        ("a record that was cut off is no hour", len(small_records(good[:-60])[0]) < 4),
        ("the stops of the game are added up", stops("5 hooks_placed stops=2 total_us=900 longest_us=700 let_go=1 longest_let_go_us=200\n9 hooks_placed stops=1 total_us=300 longest_us=300 let_go=0 longest_let_go_us=0\n", "hooks_placed") == (3, 1200, 700, 1, 200) and stops("5 ready\n", "hooks_placed") is None),
        ("who plays is read from what the game's memory says", [Observing(f"played {said} countries").alone for said in ("0, viewed 23, people play nobody, the computer 439 of 439", "23, viewed 0, people play 23, the computer 438 of 439", "0, viewed 23, people play 5, the computer 438 of 439", "0, viewed 23, people play nobody, the computer 438 of 439", "0, viewed 23, people play nobody, the computer 0 of 0")] == [True, False, False, False, False]),
        ("the date of an hour", date_of(60791051) == "1939.8.14.12" and date_of(60791076) == "1939.8.15.13"),
        ("hooks are told from other changes, also two side by side", only_there([(100, 5), (200, 25)], [100, 200, 220])[0] and not only_there([(100, 5)], [100, 200])[0] and not only_there([(100, 5), (300, 1)], [100])[0]),
        ("the families of a list that have a hook, as the status names them", families_in('FAMILY(a, "first", OPTIONAL)\nFAMILY(c, "other", OPTIONAL)\nHOOK(d, a, NO_MARKS)\nOWN(d, 1, 0x30, 0x90)\nNOTE(d)\n') == {"first"}),
        ("the hooks of a list are known by name", names_in("/* x */\nFAMILY(a, b)\nMARKS(c, a)\nHOOK(d, a, NO_MARKS)\nOWN(d, 1, 0x30, 0x90)\nNOTE(d)\nCALL_SEEN(e, a)\n") == {"d", "e"}),
        ("commented-out hooks are detected while the generated banner passes",
         commented_hooks_in('/* Written by tools/blood/join.py from every hooks.def. */\nHOOK(d, a, NO_MARKS)\n') == []
         and len(commented_hooks_in('/* HOOK(hourly, hours, NO_MARKS, HOUR, NEITHER, 0x1f34d0, NONE, 2, (u64, u64)) */\n')) == 1),
        ("essential and unexpected families cannot hide behind cause suffixes or empty hooks",
         judge_failed_families([{"family": "hourly", "site": "hourly", "stage": "construction", "cause": f"forwarder x: {NOBODY_READS}"}], {"hourly"}, essential={"hourly"})[1] != []
         and judge_failed_families([{"family": "hourly", "site": "", "stage": "construction", "cause": HAS_NONE}], set(), essential={"hourly"})[1] != []
         and judge_failed_families([{"family": "advisor_changes", "site": "advisor_construct", "stage": "sentinel", "cause": DISABLED[2]}], {"advisor_changes"}, essential={"hourly"})[1] != []
         and judge_failed_families([{"family": "advisor_changes", "site": "advisor_construct", "stage": "construction", "cause": NOBODY_READS}], {"advisor_changes"}, essential={"hourly"}, expected_unread=None)[1] == []),
        ("missing, zero, negative, or mismatched stage call counts in hour_stages fail naming the stage by default",
         judge_hour_stages({"hours": 10, "reading": {"ordinary": {"hours": 9}, "midnight": {"hours": 0}, "whole": {"hours": 1}}, "hour_stages": {"totals": [{"stage": s, "calls": 10} for s in sorted(SHIP_HOUR_STAGES)]}}) == []
         and any("army" in e for e in judge_hour_stages({"hours": 10, "hour_stages": {"totals": [{"stage": s, "calls": 10} for s in sorted(SHIP_HOUR_STAGES) if s != "army"]}}))
         and any("missing hour_stages" in e for e in judge_hour_stages({"hours": 10}))
         and any("army" in e and "0 calls" in e for e in judge_hour_stages({"hours": 10, "hour_stages": {"totals": [{"stage": s, "calls": 0 if s == "army" else 10} for s in sorted(SHIP_HOUR_STAGES)]}}))
         and any("army" in e and "1 calls" in e for e in judge_hour_stages({"hours": 123, "reading": {"ordinary": {"hours": 108}, "midnight": {"hours": 4}, "whole": {"hours": 1}}, "hour_stages": {"totals": [{"stage": s, "calls": 1 if s == "army" else 113} for s in sorted(SHIP_HOUR_STAGES)]}}))
         and any("army" in e and "negative calls -1" in e for e in judge_hour_stages({"hours": 123, "reading": {"ordinary": {"hours": 108}, "midnight": {"hours": 4}, "whole": {"hours": 1}}, "hour_stages": {"totals": [{"stage": s, "calls": -1 if s == "army" else 113} for s in sorted(SHIP_HOUR_STAGES)]}}))
         and any("army" in e and "expected 113" in e for e in judge_hour_stages({"hours": 123, "reading": {"ordinary": {"hours": 108}, "midnight": {"hours": 4}, "whole": {"hours": 1}}, "hour_stages": {"totals": [{"stage": s, "calls": 1} for s in sorted(SHIP_HOUR_STAGES)]}}))),
        ("changed code is found by its place", changes({4096: bytes(9000)}, {4096: bytes(5000) + b"\1\1\0\0\1" + bytes(3995)}) == [(9096, 5)] and changes({0: bytes(8)}, {0: bytes(8)}) == []),
        ("replacing another version waits past the first discarded session for the one that really records",
         not is_replaced_recording("Ending the recording left by a recorder that stopped\nRecording process 1. Spool: C:\\03 today dies\\sessions\\1-2\ndetached; waiting for the first recorded game hour.\nNothing was recorded in this session.\n", "1-2", "recording", {"1-1"})
         and not is_replaced_recording("Recording process 1. Spool: sessions/1-2\nrecording; waiting for the first recorded game hour.\nNothing was recorded in this session.\n", "1-2", "recording", {"1-1"})
         and is_replaced_recording("Ending the recording left by a recorder that stopped\nRecording process 1. Spool: C:\\03 today dies\\sessions\\1-2\nNothing was recorded in this session.\nRecording process 1. Spool: C:\\03 today dies\\sessions\\1-3\nrecording; waiting for the first recorded game hour.\n", "1-3", "recording", {"1-1"})
         and not is_replaced_recording("Ending the recording left by a recorder that stopped\nRecording process 1. Spool: C:\\03 today dies\\sessions\\1-3\nrecording; waiting for the first recorded game hour.\n", "1-2", "recording", {"1-1"})),
        ("a live session can continue only after an explicit takeover",
         is_replaced_recording(TAKES_OVER + "\nRecording process 1. Spool: sessions/1-2\nrecording: 879 hours\n", "1-2", "recording", {"1-2"})
         and not is_replaced_recording("Recording process 1. Spool: sessions/1-2\nrecording: 879 hours\n", "1-2", "recording", {"1-2"})),
    ]
    for what, broken in (("a damaged length", b"\1" + good[1:]), ("a damaged hour", good[:40] + bytes([good[40] ^ 1]) + good[41:])):
        try:
            small_records(broken)
            cases.append((f"{what} is noticed", False))
        except ValueError:
            cases.append((f"{what} is noticed", True))
    run = Run.__new__(Run)
    run.env, run.late, run.job, run.earlier, run.say = dict(os.environ), False, ends_with_us(), [], print
    begun = []
    for _ in range(3):
        begun.append(run.start([sys.executable, "-c", "input()"], stdin=subprocess.PIPE))
        run.end()
    cases.append(("a program can be started right after all that ran before it were ended, and is ended with its own", all(one.wait(30) == 1 for one in begun) and not run.job.active()))
    try:
        run.start([str(HERE / "nobody.exe"), "x"])
        cases.append(("a program that can't be started is named", False))
    except Stop as why:
        cases.append(("a program that can't be started is named", str(why).startswith("nobody.exe can't be started: ")))
    itself = Game(os.getpid())
    name = Path(sys.executable).name.lower()
    program = next((known for known, *_ in itself.modules() if known.lower().startswith("python") and known.lower().endswith(".exe")), name).lower()
    counts, code = itself.counts(), itself.code(program)
    cases.append(("a process can be read", itself.running() and not itself.hangs() and counts["threads"] >= 1 and counts["handles"] > 10 and counts["private MiB"] > 1 and sum(map(len, code.values())) > 1000 and changes(code, itself.code(program)) == []))
    cases.append(("it can be told whether another recorder runs", isinstance(other_recorders(), list)))
    (HERE.parents[1] / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=HERE.parents[1] / "build") as folder:
        root = Path(folder)
        programs = root / "bin_today"
        programs.mkdir()
        (programs / identity.CLI).write_bytes(b"Rust CLI")
        for source, error in ((None, "ship requires"), (programs, "contains Rust's")):
            options = argparse.Namespace(programs=programs, ship_programs=source, rust_programs=False)
            try:
                identity.ship_programs(options)
                cases.append(("unidentified ship programs refused", False))
            except SystemExit as why:
                cases.append((str(why), error in str(why)))
        options.ship_programs, options.rust_programs = None, True
        cases.append(("the Rust control is explicit", identity.ship_programs(options) == programs))
        identity.save(root, True, ["today"])
        cases.append(("the Rust control records through its CLI", identity.command(root, "ship") == identity.CLI))
        ship = root / "bin_ship"
        ship.mkdir()
        (programs / identity.RECORDER).write_bytes(b"Rust recorder")
        (ship / identity.CLI).write_bytes(b"Blood inspect and sizes")
        (ship / identity.RECORDER).write_bytes(b"Blood --recorder-helper SDL3.dll")
        options.ship_programs, options.rust_programs = ship, False
        try:
            identity.ship_programs(options)
            cases.append(("missing recorder runtime refused", False))
        except SystemExit as why:
            cases.append(("missing recorder runtime refused", "SDL3.dll" in str(why)))
        (ship / "SDL3.dll").write_bytes(b"runtime")
        into = root / "staged"
        into.mkdir()
        identity.stage(identity.ship_programs(options), into, False)
        identity.save(root, False, ["today", "ship"])
        cases.append(("Blood records directly with its runtime and Rust reads the clock",
                      identity.command(root, "ship") == identity.RECORDER and identity.command(root, "today") == identity.CLI
                      and (into / "SDL3.dll").read_bytes() == b"runtime"))
        identity.save(root, False, ["today"], standin=True)
        lines = []
        images = identity.Images(argparse.Namespace(made=root, folder=root, say=lines.append), "ship")
        try:
            images.starting(os.getpid())
            cases.append(("the running image differs from the build", False))
        except RuntimeError:
            cases.append(("the running image differs from the build and its version and hash are logged",
                          len(lines) == 1 and "unknown version=" in lines[0] and identity.digest(sys.executable) in lines[0]))

        path = Path(folder) / "progress"
        path.write_text("1 begun\n", encoding="utf-8")
        kept = Kept(path)
        with open(path, "a", encoding="utf-8") as more:
            more.write("2 done\n")
        path.unlink()
        cases.append(("a file can be read after somebody deleted it", not path.exists() and kept.text().split() == ["1", "begun", "2", "done"]))
        kept.file.close()
        cases.append(("each run has a folder of its own", [numbered(Path(folder), "run").name for _ in range(2)] == ["run01", "run02"]))
        own_stack = (
            "\n.  0  Id: 1.2 Suspend: 0 Teb: 0 Unfrozen\nChild-SP RetAddr Call Site\n"
            "00000024`a0bfdf28 00007ffe`062de5f7 ntdll!NtCreateFile+0x14\n"
            "00000024`a0bfe0b0 00007ff6`7d9b3ce8 KERNELBASE!CreateFileW+0x97\n"
            "00000024`a0bff7b0 00007ffe`08af9c6c kernel32!BaseThreadInitThunk+0x17\n"
            "\n   1  Id: 1.3 Suspend: 0 Teb: 0 Unfrozen\nChild-SP RetAddr Call Site\n"
            "00000024`a0bfdf28 00007ffe`062de5f7 ntdll!NtWaitForSingleObject+0x14\n"
            "00000024`a0bfe0b0 00007ff6`7d9b3ce8 collector!worker_loop+0x20\n"
            "00000024`a0bff7b0 00007ffe`08af9c6c kernel32!BaseThreadInitThunk+0x17\n"
        )
        in_collector = (
            "\n.  0  Id: 1.2 Suspend: 0 Teb: 0 Unfrozen\nChild-SP RetAddr Call Site\n"
            "00000024`a0bfdf28 00007ffe`062de5f7 collector!hook_gate+0x10\n"
            "00000024`a0bfe0b0 00007ff6`7d9b3ce8 hoi4!tick+0x40\n"
            "00000024`a0bfe110 00007ff6`7d9b3ce8 hoi4!run+0x10\n"
            "00000024`a0bff7b0 00007ffe`08af9c6c kernel32!BaseThreadInitThunk+0x17\n"
            "00000024`a0bff7e0 00000000`00000000 ntdll!RtlUserThreadStart+0x2c\n"
        )
        n0, bad0, top0 = stacks_in(own_stack)
        n1, bad1, _ = stacks_in(in_collector)
        cases.append(("dump stacks separate collector's own threads from a game thread in our code", n0 == 2 and not bad0 and top0[:2] == ["ntdll!NtCreateFile+0x14", "KERNELBASE!CreateFileW+0x97"] and n1 == 1 and len(bad1) == 1))

        class FakeGame:
            def __init__(self, hung_for): self.hung_for, self.began, self.dumped = hung_for, time.monotonic(), 0
            def hangs(self): return time.monotonic() - self.began < self.hung_for
            def dump(self, p): self.dumped += 1; Path(p).write_bytes(b"dmp")

        def try_wait(hung_for, inspect_result, until_at, hours=lambda: 7):
            from unittest.mock import patch
            now = 1.0

            def tick(seconds):
                nonlocal now
                now += seconds

            with patch.object(time, "monotonic", lambda: now), patch.object(time, "sleep", tick):
                return simulated_wait(hung_for, inspect_result, until_at, hours)

        def simulated_wait(hung_for, inspect_result, until_at, hours):
            w = Run.__new__(Run)
            w.out, w.recorder, w.said, w.HUNG_DUMP_S, w.HUNG_LIMIT_S = Path(folder), None, [], 0.05, 0.25
            w.say = w.said.append
            w.look_at_game = lambda _: None
            w.game = FakeGame(hung_for)
            w.inspect_hung_dump, w.hour = lambda _: inspect_result, hours
            began = time.monotonic()
            try:
                w.wait(lambda: time.monotonic() - began >= until_at, 5, "step")
                return None, w.said, w.game.dumped
            except Stop as stop:
                return str(stop), w.said, w.game.dumped

        e_ours, s_ours, d_ours = try_wait(1.0, (2, ["collector!hook_gate"], ["collector!hook_gate"], None), 1.0)
        e_ok, s_ok, d_ok = try_wait(0.15, (2, [], ["ntdll!NtCreateFile+0x14"], None), 0.2)
        e_lim, s_lim, d_lim = try_wait(1.0, (2, [], ["ntdll!NtCreateFile+0x14"], None), 1.0)
        e_miss, _, _ = try_wait(1.0, (0, [], [], "cdb.exe not found"), 1.0)
        cases.append(("hung window stops at 5 s when a game thread is in our collector or cdb is missing", d_ours == 1 and "stands in our collector" in (e_ours or "") and any("collector" in l for l in s_ours) and "doesn't answer" in (e_miss or "")))
        played = iter(range(100, 10_000))
        e_on, s_on, d_on = try_wait(0.15, (2, ["collector!hook_gate"], ["collector!hook_gate"], None), 0.2, lambda: next(played))
        cases.append(("a window that doesn't answer is no hang while the game's hour goes on", e_on is None and d_on == 1 and any("plays on, from hour 100 to 101" in l for l in s_on)))
        cases.append(("hung window outside our code logs LOOK and continues up to 120 s", e_ok is None and d_ok == 1 and any(l.startswith("LOOK") and "ntdll!NtCreateFile+0x14" in l for l in s_ok) and "after 0.25 s" in (e_lim or "") and d_lim == 1))
    with tempfile.TemporaryDirectory() as folder:
        def told(ship, today):
            run = Run.__new__(Run)
            run.made, run.bad, lines = Path(folder), 0, []
            run.say = lines.append
            for name, holds in (("bin_ship", ship), ("bin_today", today)):
                (run.made / name).mkdir(exist_ok=True)
                (run.made / name / "collector.dll").write_bytes(b"dll")
                (run.made / name / RECORDER).write_bytes(holds)
            identity.save(run.made, False, ["ship"])
            try:
                run.tell_recorders("ship", "today", own=True)
            except Stop as why:
                return str(why), lines, run
            return None, lines, run
        ours, rust = b"xx" + OF_BLOOD + b"xx", b"recording.rs"
        stop, lines, run = told(ours, rust)
        cases.append(("every run says which program records in each folder, by its maker and hash, and starts ours by itself", stop is None and "OURS (Blood)" in lines[0] and hashlib.sha256(ours).hexdigest() in lines[0] and "TODAY'S (Rust)" in lines[2]
                      and run.cli("ship").name == RECORDER and run.cli("today").name == "battleplan-cli.exe"))
        cases.append(("a pace of `ship` with today's recorder is refused, and so is `today` with ours", told(rust, rust)[0] == "bin_ship records with our own recorder" and told(ours, ours)[0] == "bin_today records with today's recorder"))
    for what, ok in cases:
        print(f"{'PASS' if ok else 'FAIL'} the game run: {what}", flush=True)
    return all(ok for _, ok in cases)


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    made = verbs.add_parser("build")
    made.add_argument("--programs", required=True)
    identity.build_options(made)
    made.add_argument("--out", required=True)
    played = verbs.add_parser("run")
    for name in ("--out", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    for name in ("--other-save", "--steps", "--clicks", "--cdb"):
        played.add_argument(name)
    played.add_argument("--limit", type=float, default=150)
    played.add_argument("--days", type=int, default=10)
    played.add_argument("--patience", type=float, default=45, help=argparse.SUPPRESS)
    played.add_argument("--raised", action=argparse.BooleanOptionalAction, default=True, help="the game goes before our own work; --no-raised for a trial on a full computer")
    verbs.add_parser("check")
    asked = parser.parse_args(words)
    if asked.verb == "run":
        return play(asked)
    return 0 if {"build": build, "check": check}[asked.verb](asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
