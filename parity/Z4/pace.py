"""How much a recorder slows the game down: none, ours and today's by turns in one game, measured from outside and for all of them alike.

    python tools/blood.py ticket game --why "pace" -- python parity/Z4/pace.py run --out OUT --game HOI4.EXE --save A.hoi4 --profiles DIR
        plays rounds on --threads 16 (or 8, or 4, or 16,8,4 one after the other) and is over after --minutes 9 for each. OUT is that of
        `whole_game.py build`: bin_ship is all of ours, bin_today all of today's. The arm `dll` (--arms none,dll,ours,today) is bin_dll, our DLL behind today's recorder: what `ours`
        was in every run before 26 December, 13:00. The arm `last` (--arms none,ours,last,today) is bin_last, the recorder before this one with all of its own: two of ours are compared only by turns in one run. It comes from
        `whole_game.py build --last`.
         The arm `level` is bin_level, an earlier build of ours to hold this one against: for side.c one that works beside the game at the game's own priority. --raised puts
        the game one class above the other programs of this computer: without it a thread that gives way to the game gives way to them too, and has no turn while they fill the processors. Each run makes a folder run01, run02 .. with result.txt and pace.jsonl,
        a line for each stretch with everything that was measured.
    python parity/Z4/pace.py judge RUN/pace.jsonl ..   says again what the stretches show, those of several runs together. Starts nothing.
    python parity/Z4/pace.py check                     tries all that needs no game. standin.py plays rounds with a program that only
        pretends to be the game.

**What slows the game, by experiment.** With --arms none,hooks,told,open,read-low,apart-recorder,apart,ours the same library of ours plays each stretch, and from its twenty-first hour on something of its work is left out. bin_ship is then a build that can do that
(branch blood/less-work-5-causes, never shipped): it goes by an event of Windows that this script makes, and says by setting it that it obeys.
  hooks           the hooks stand and tell, the gate shuts and opens, and nothing is read.
  told            the hour is read behind the gate and told, and nothing is written or handed to the recorder. (Read and not told can't be played: what no hour has settled the next one reads whole, 40 ms of it.)
  open            everything, but the gate opens before the reading begins. What is read may be torn: for this figure alone, never a recording.
  read-level      everything, but the hour is read at the game's own priority until a thread of the game waits at the gate, and only then above it.          read-low   the same below the game's.
  lines           the hooks, and behind the gate each line that the pass compares is read once, with our copies.   stream   the hooks, and beside the game 32 MB of our own are gone through once.
  marks           the hooks, and what they have marked is taken each hour.
  apart           everything, but the collector's threads and the recorder have as many processors of their own as the game has, so only the competition for them falls away.
  apart-recorder  the same for the recorder alone. Both need no special build.
From these the judge makes a table whose lines add up to what `ours` costs, for each is the difference of two neighbours: hooks - none, told - hooks, ours - told.
Their recordings lack hours on purpose: a run with such arms compares no shared hours.

One round holds each arm once: `none`, `ours`, `today`, and with --arms `again` as well (nothing in the game either: the control). Every
stretch goes the same way: the game is paused, the recorder comes or nobody does, the game plays on at top speed, five or six days that are told
apart, for the whole tables of a recording's first hour keep the recorder busy for some three seconds, once a session, and its first two commits come at hours 48 and 96; then --hours that count, from midnight to midnight, a pause, and the recorder goes. The order changes from round to round: after three
rounds each arm has stood once in each place, after six also equally often behind each other one; with four arms four rounds do both. All stretches follow each other in one
game, so that neighbours have the same load and nearly the same campaign. With --fresh each has a game of its own from the same save: the
very same days, at two minutes more for each.

--threads gives the game and the recorder so many of the computer's threads (its last ones), once the game is loaded: started on fewer it
hangs. The game's crew stays as large as it was made at the start, on a smaller computer it would be smaller. Nobody else is held back.

What is measured, by Windows and by the game's own clock, never by a recorder:
  hour       from the change of the game's hour to the next, read from its memory twice a millisecond. This is what the user feels.
  deciding   the processor time of the thread that plays the hours, by its cycles; `waits` is the rest of the hour, in which it stood still.
  game       the processor time of all threads of the game that don't come from the collector; `collector` those that do; `recorder` the
             processes beside the game.
  wanted     how many threads of everybody else ran or were ready to run, in the mean of three looks a second. What others GOT falls as soon as
             we take more, what they wanted doesn't: so this tells whether the load has changed.
  full       how busy the threads were that the game may use.
The recorders' own words (calls, time in hooks, time at the gate, lost and late hours) are kept beside it, as the difference between two status
files in the middle of the stretch (the sample of a thread's first call is not in it, which is hundreds of times dearer than the others), and
lost and late hours are read once more after the recorder leaves. Each recorder is attached once before the first round so hashing the game's
files into the cache is in no stretch.

What counts: the differences between two arms of the same round, over all rounds, with the least, the greatest and the 95 % interval of the
mean. A pair is unusable, and said to be, when others wanted a quarter more threads in one half than in the other, and at least one more.
"A hundredth" is shown when the upper end of ours lies below a hundredth of the lower end of today's, and never by dividing two means."""
import argparse
import contextlib
import ctypes as c
from ctypes import wintypes as w
import json
import math
import os
from pathlib import Path
import statistics
import struct
import subprocess
import sys
import threading
import time

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "tools" / "blood"), str(HERE.parents[1] / "tools" / "local")]
import game as first_runs
from game import DAY, Stop, fence, last_of
import whole_game
import machine

# So many days are played before anything counts, by every arm.
SETTLED = 5
# What a build for the experiment leaves out, by the number of its event (ledger.h there), and whose threads get processors that the game doesn't have.
CAUSES, APART = {"hooks": 1, "told": 3, "open": 4, "read-level": 5, "read-low": 6, "lines": 7, "stream": 8, "marks": 9}, ("apart", "apart-recorder")
STEPS = (("hooks", "none", "the hooks, and the gate without a reading"), ("told", "hooks", "reading an hour behind the gate, and telling it"), ("ours", "told", "writing it, and the recorder"))
ASIDE = (("lines", "hooks", "what the game loses when somebody has read the lines that we compare, and our copies of them"), ("stream", "hooks", "what it loses when 32 MB of our own have gone through the caches"), ("marks", "hooks", "what it costs that the hooks' marks are taken each hour, and set again"), ("ours", "read-level", "of all that: that the hour is read above the game and not beside it"), ("ours", "read-low", "of all that: that it is read above the game and not below it"), ("ours", "open", "of all that: that the game waits while the gate is shut"), ("ours", "apart", "of all that: the processors that all of ours take from the game"), ("ours", "apart-recorder", "of all that: those that the recorder takes"))
ARMS = {"none": None, "again": None, "ours": "ship", "last": "last", "today": "today", "dll": "dll", "level": "level", **dict.fromkeys((*CAUSES, *APART), "ship")}
PAIRS = (("again", "none"), ("today", "none"), ("dll", "none"), ("last", "none"), ("level", "none"), ("ours", "none"), ("ours", "dll"), ("ours", "level"), ("ours", "last"), ("ours", "today"), *((arm, "none") for arm in (*CAUSES, *APART)), *((a, b) for a, b, _ in (*STEPS, *ASIDE) if b != "none"))
T95 = [12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086, 2.080, 2.074, 2.069, 2.064]


def orders(count):
    """Orders in which each arm stands once in each place and equally often behind each other one."""
    row = [0, *(step for i in range(1, count // 2 + 1) for step in (i, count - i))][:count]
    rows = [[(one + shift) % count for one in row] for shift in range(count)]
    return rows if count % 2 == 0 else rows + [one[::-1] for one in rows]


class Threads:
    """The threads of one process: whose code each began in, and how many cycles it has used."""

    def __init__(self, process, modules):
        self.k, self.process, self.modules, self.open = c.WinDLL("kernel32", use_last_error=True), process, modules, {}
        self.k.OpenThread.restype = w.HANDLE
        self.k.QueryThreadCycleTime.argtypes = [w.HANDLE, c.POINTER(c.c_uint64)]
        self.k.CloseHandle.argtypes = [w.HANDLE]
        self.ask = c.WinDLL("ntdll").NtQueryInformationThread
        self.ask.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.ULONG, c.c_void_p]

    def find(self, listed):
        for thread in listed:
            if thread not in self.open and (handle := self.k.OpenThread(0x0840, False, thread)):
                at = c.c_uint64()
                self.ask(handle, 9, c.byref(at), 8, None)
                home = next((name.lower() for name, base, size in self.modules if base <= at.value < base + size), "")
                self.open[thread] = (handle, home)

    def cycles(self):
        used, now = {}, c.c_uint64()
        for thread, (handle, _) in list(self.open.items()):
            if self.k.QueryThreadCycleTime(handle, c.byref(now)):
                used[thread] = now.value
        return used

    def close(self):
        for handle, _ in self.open.values():
            self.k.CloseHandle(handle)
        self.open = {}


class Apart:
    """Gives the threads of the collector, and the recorder, as many of the computer's threads as the game has, but others. The game's process gets all of both, for Windows lets no thread out of its process's own; each of its threads is held to those it had."""

    def __init__(self, game, recorders, threads, is_ours):
        self.k, self.game, self.is_ours, self.moved, self.failed = c.WinDLL("kernel32", use_last_error=True), game, is_ours, {}, 0
        self.k.OpenThread.restype = self.k.OpenProcess.restype = w.HANDLE
        self.k.SetThreadAffinityMask.argtypes, self.k.SetThreadAffinityMask.restype = [w.HANDLE, c.c_size_t], c.c_size_t
        self.k.SetProcessAffinityMask.argtypes = [w.HANDLE, c.c_size_t]
        self.k.CloseHandle.argtypes = [w.HANDLE]
        whole = fence(os.getpid(), None)
        self.own = last_of(whole, threads)
        self.others = last_of(whole & ~self.own, threads)
        if self.others.bit_count() != threads:
            raise Stop(f"this computer has no {threads} threads beside those of the game")
        for process in recorders:
            self.hold(process, self.others)
        if is_ours:
            self.hold(game, self.own | self.others)

    def hold(self, process, mask):
        handle = self.k.OpenProcess(0x1200, False, process)
        held = handle and self.k.SetProcessAffinityMask(handle, mask)
        if handle:
            self.k.CloseHandle(handle)
        if not held:
            raise Stop(f"process {process} can't be held to {mask:#x}")

    def find(self, listed):
        """Every thread that wasn't there at the last look."""
        for thread in listed if self.is_ours else ():
            if thread not in self.moved and (handle := self.k.OpenThread(0x0060, False, thread)):
                self.moved[thread] = self.others if self.is_ours(thread) else self.own
                self.failed += not self.k.SetThreadAffinityMask(handle, self.moved[thread])
                self.k.CloseHandle(handle)

    def end(self):
        if self.is_ours:
            self.hold(self.game, self.own)


class Load(threading.Thread):
    """Three times a second: how many threads of everybody else run or are ready to run, and which threads the game has. The counters of
    the processors are read when somebody asks."""
    READY, EVERY = {1, 2, 3, 7}, 0.33

    def __init__(self, game, ours, seen):
        super().__init__(daemon=True)
        self.ask = c.WinDLL("ntdll").NtQuerySystemInformation
        self.game, self.ours, self.seen, self.wanted, self.over, self.size = game, ours, seen, [], threading.Event(), 1 << 22

    def asked(self, what, size):
        while True:
            into, needed = c.create_string_buffer(size), w.ULONG()
            said = self.ask(what, into, size, c.byref(needed)) & 0xFFFFFFFF
            if said != 0xC0000004:
                if said:
                    raise OSError(said, "Windows doesn't say who runs")
                return into.raw[:needed.value]
            size = needed.value + (1 << 18)

    def look(self):
        """How many threads of each program but ours want a processor now, and the numbers of the game's."""
        data, at, wanted, ours, threads = self.asked(5, self.size), 0, {}, self.ours() | {0}, []
        while True:
            following, count = struct.unpack_from("<II", data, at)
            process = struct.unpack_from("<Q", data, at + 0x50)[0]
            if process == self.game:
                threads = [struct.unpack_from("<Q", data, at + 0x100 + 80 * i + 48)[0] for i in range(count)]
            elif process not in ours:
                wanted[process] = sum(struct.unpack_from("<I", data, at + 0x100 + 80 * i + 68)[0] in self.READY for i in range(count))
            if not following:
                return wanted, threads
            at += following

    def busy(self):
        """Seconds each of the computer's threads has worked."""
        data = self.asked(8, 48 * 64)
        return [(kernel - idle + user) / 1e7 for idle, kernel, user in (struct.unpack_from("<qqq", data, at) for at in range(0, len(data), 48))]

    def run(self):
        while not self.over.wait(self.EVERY):
            wanted, threads = self.look()
            self.wanted.append((time.perf_counter_ns(), sum(wanted.values())))
            self.seen(threads)

    def end(self):
        self.over.set()
        self.join(5)


def cycles_a_second():
    """How fast a thread's cycles run, by the fastest of a hundred looks at our own: whoever lost his processor meanwhile was slower."""
    k, best = c.WinDLL("kernel32"), 0
    k.GetCurrentThread.restype, k.QueryThreadCycleTime.argtypes = w.HANDLE, [w.HANDLE, c.POINTER(c.c_uint64)]
    own, a, b = k.GetCurrentThread(), c.c_uint64(), c.c_uint64()
    for _ in range(100):
        k.QueryThreadCycleTime(own, c.byref(a))
        begun = time.perf_counter()
        while time.perf_counter() - begun < 0.004:
            pass
        k.QueryThreadCycleTime(own, c.byref(b))
        best = max(best, (b.value - a.value) / (time.perf_counter() - begun))
    return best


class Hours(threading.Thread):
    """Notes when each hour of the game begins, twice a millisecond, and takes a look at all counters at the hours that were asked for. Its
    thread goes before all others, the same for every arm: on a full computer it noticed the end of a stretch up to nine hours late. So
    the length of an hour comes from `starts` alone, where a reading during which it lost its processor doesn't count, and what the
    counters say is divided by the hours that fit between the two looks at them."""

    def __init__(self, game, at, look):
        super().__init__(daemon=True)
        self.game, self.at, self.look, self.starts, self.looks, self.over, self.why = game, at, look, [], {}, threading.Event(), None

    def run(self):
        k, last = c.WinDLL("kernel32"), None
        k.GetCurrentThread.restype, k.SetThreadPriority.argtypes = w.HANDLE, [w.HANDLE, c.c_int]
        k.SetThreadPriority(k.GetCurrentThread(), 15)
        while not self.over.is_set():
            try:
                asked = time.perf_counter_ns()
                hour = int.from_bytes(self.game.read(self.at, 4), "little", signed=True)
                if time.perf_counter_ns() - asked > 1_000_000:
                    continue
                if hour != last:
                    last = hour
                    self.starts.append((hour, asked))
                    for wanted in [one for one, seen in self.looks.items() if seen is None and hour >= one]:
                        self.looks[wanted] = {"hour": hour, **self.look()}
            except Exception as why:
                self.why = repr(why)
                return
            time.sleep(0.0005)

    def end(self):
        self.over.set()
        self.join(5)


def kinds(starts, first, last):
    """The length of each hour from `first` up to `last`, in ms: the ordinary ones, the two around each midnight, the two around the first
    midnight of a month. Two, because nobody has to know whether the game does a day's work before or after it turns the clock. Hours that
    went by between two readings share the time."""
    found = {"ordinary": [], "midnight": [], "month": []}
    for (hour, at), (following, then) in zip(starts, starts[1:]):
        for one in range(hour, following):
            if first <= one < last:
                day = first_runs.date_of(one + 1).split(".")[2] if one % DAY == DAY - 1 else first_runs.date_of(one).split(".")[2] if one % DAY == 0 else None
                found["ordinary" if day is None else "month" if day == "1" else "midnight"].append((then - at) / 1e6 / (following - hour))
    return found


def own_words(status):
    """What a recorder says of itself, as sums that two status files can be subtracted by."""
    families = (status.get("hook_timing") or {}).get("families") or {}
    capture = status.get("capture") or {}
    by = {name: [one.get("calls") or 0, one.get("sampled_calls") or 0, one.get("sampled_detour_ns") or 0, one.get("estimated_detour_ns") or 0] for name, one in families.items()}
    # Of a build that leaves hours out only the gate knows how many went by.
    return {"hours": (status.get("gate") or {}).get("readings") or status.get("hours") or 0, "families": by, "waited_ns": capture.get("writer_wait_ns") or 0, "longest_ns": capture.get("writer_wait_max_ns") or 0,
            "capture_ns": capture.get("beside_ns") or 0, "lost": status.get("dropped_frames") or 0, "late": capture.get("hours_late") or 0}


def said_between(early, late):
    """Calls, time in hooks and time at the gate for an hour. Ours reckons the time of each family itself; today's tells its samples, and a
    family without a second one gives the mean of all others'."""
    hours = late["hours"] - early["hours"]
    if hours <= 0:
        return None
    each = {name: [b - a for a, b in zip(early["families"].get(name, [0] * 4), late["families"][name])] for name in late["families"]}
    sampled, time_ns = sum(one[1] for one in each.values() if one[1]), sum(one[2] for one in each.values() if one[1])
    mean = time_ns / sampled if sampled else 0
    hooks = sum(one[3] or one[0] * (one[2] / one[1] if one[1] else mean) for name, one in each.items() if name != "hourly")
    return {"hours": hours, "calls": sum(one[0] for one in each.values()) / hours, "samples": sampled, "hooks_ms": hooks / hours / 1e6 if sampled else None,
            "waited_ms": (late["waited_ns"] - early["waited_ns"]) / hours / 1e6, "capture_ms": (late["capture_ns"] - early["capture_ns"]) / hours / 1e6, "longest_ms": late["longest_ns"] / 1e6,
            "lost": late["lost"], "late": late["late"]}


def merge_final(said, final):
    """Carries lost, late and longest writer wait from the status written after go() into a stretch's own words."""
    if said is None:
        return {"hours": final["hours"], "calls": 0, "samples": 0, "hooks_ms": None, "waited_ms": 0, "capture_ms": 0,
                "longest_ms": final["longest_ns"] / 1e6, "lost": final["lost"], "late": final["late"]}
    return {**said, "lost": max(said["lost"], final["lost"]), "late": max(said["late"], final["late"]),
            "longest_ms": max(said["longest_ms"], final["longest_ns"] / 1e6)}


class Pace(first_runs.Run):
    def __init__(self, asked):
        super().__init__(asked)
        self.arms = asked.arms.split(",")
        for arm in self.arms:
            if ARMS[arm] and not (self.made / f"bin_{ARMS[arm]}" / "collector.dll").is_file():
                raise SystemExit(f"{self.made} has no bin_{ARMS[arm]} for {arm}")
        self.speed, self.at, self.lines, self.threads = cycles_a_second(), None, self.out / "pace.jsonl", os.cpu_count()
        self.cause, self.arm = None, None
        sys.setswitchinterval(0.0005)

    def fence_all(self, threads):
        self.threads = threads
        self.fence(self.game.process, "game")

    def recorders(self):
        k, ids = machine.kernel32(), machine.process_id_list(256)()
        if not self.recorder or not k.QueryInformationJobObject(self.recorder_job.handle, 3, c.byref(ids), c.sizeof(ids), None):
            return set()
        return set(ids.pids[:ids.listed])

    def new_game(self):
        self.doing = "starting the game"
        whole_game.nobody_plays()
        self.launch()
        self.find_hour()

    def warm_recorders(self):
        """Attaches each recorder once before the first round so hashing the game's files into the cache is in no stretch."""
        flavours = [(arm, flavour) for flavour, arm in {ARMS[arm]: arm for arm in reversed(self.arms) if ARMS[arm]}.items()]
        if not flavours:
            return
        if self.asked.fresh:
            self.new_game()
        for arm, flavour in flavours:
            self.doing = f"warming {arm} before the first round"
            if not self.attach(flavour, name=f"warm {arm}", may_hang=True):
                raise Stop(f"{arm} doesn't record: {self.complaint()}")
            self.go(flavour)
        if self.asked.fresh:
            self.end()

    def go(self, flavour):
        self.detach(flavour)
        self.wait(lambda: self.recorder.poll() is not None, 900, "the recorder has ended behind its collector")
        self.keep_for_later()
        if flavour in ("ship", "last", "level") and self.arm not in CAUSES and (lost := whole_game.missed_reads(self.status())):
            self.expect(False, f"missed reads in {self.folder.name}: {lost}")
        self.expect(not any(name.lower() == "collector.dll" for name, *_ in self.game.modules()), "the DLL has left the game", stop=True)
        self.expect(not first_runs.changes(self.code, self.game.code()), "every byte of the game's code is its own", stop=True)
        self.recorder = None

    def stretch(self, arm, hours):
        """One stretch, from a paused game to a paused game."""
        self.doing = f"a stretch of {arm} on {self.threads} threads"
        flavour, own, self.arm = ARMS[arm], {os.getpid(), self.clock.pid}, arm
        cause = self.cause_of(arm)
        before = {entry.thread for entry in self.game._each(4, first_runs.ThreadEntry(), self.game.k.Thread32First, self.game.k.Thread32Next) if entry.process == self.game.process}
        if flavour and not self.attach(flavour, name=f"{arm} {self.threads}", may_hang=True):
            raise Stop(f"{arm} doesn't record: {self.complaint()}")
        if any(name.lower() == "collector.dll" for name, *_ in self.game.modules()) != bool(flavour):
            raise Stop(f"{arm}: the wrong DLL is in the game, or none")
        threads = Threads(self.game.process, self.game.modules())
        load = Load(self.game.process, lambda: own | self.recorders(), threads.find)
        threads.find(load.look()[1])

        def is_ours(thread):
            home = threads.open[thread][1] if thread in threads.open else ""
            return home == "collector.dll" or bool(flavour and thread not in before and home != "hoi4.exe")

        apart = Apart(self.game.process, self.recorders(), self.threads, is_ours if arm == "apart" else None) if arm in APART else None
        if apart:
            load.seen = lambda listed: (threads.find(listed), apart.find(listed))
            load.seen(load.look()[1])

        def look():
            return {"at": time.perf_counter_ns(), "faults": self.game.counts()["faults"], "cycles": threads.cycles(), "busy": load.busy(), "beside": self.recorder_job.usage()[0] if flavour else 0.0,
                    "said": own_words(self.status()) if flavour else None}

        begun, once = self.present()["hour"], self.recorder_job.usage()[0] if flavour else 0.0
        first = (begun + SETTLED * DAY + DAY - 1) // DAY * DAY
        watch = Hours(self.game, self.at, look)
        watch.looks = {first: None, first + hours: None}
        watch.start()
        load.start()
        self.pause(False)
        self.wait(lambda: watch.why or watch.looks[first + hours], 120 + 3 * hours, f"{hours} hours are played", may_hang=True)
        self.pause(True)
        watch.end()
        load.end()
        if watch.why:
            raise Stop(f"the game's hour can't be read any more: {watch.why}")
        has = {fence(process, None) for process in {self.game.process, *self.recorders()}} - {None}
        if apart:
            self.expect(apart.others in has and not apart.failed, f"our threads had others than the game: {[hex(one) for one in has]}, {sum(one == apart.others for one in apart.moved.values())} of the collector's, {apart.failed} refused", stop=True)
            apart.end()
        else:
            self.expect({one.bit_count() for one in has} == {self.threads}, f"the game and the recorder had {self.threads} threads all the time: {[hex(one) for one in has]}", stop=True)
        if cause:
            self.expect(self.obeys(cause), f"{arm}: the library leaves out what it was asked to", stop=True)
        homes = {thread: home for thread, (_, home) in threads.open.items()}
        threads.close()
        early, late = watch.looks[first], watch.looks[first + hours]
        lengths, warm = kinds(watch.starts, first, first + hours), kinds(watch.starts, begun, first)
        whole = [one for kind in lengths.values() for one in kind]
        seconds, hour = (late["at"] - early["at"]) / 1e9, statistics.fmean(whole)
        played = seconds * 1000 / hour
        used = {thread: (cycles - early["cycles"].get(thread, 0)) / self.speed for thread, cycles in late["cycles"].items()}
        ours = {thread for thread in used if homes.get(thread) == "collector.dll" or (flavour and thread not in before and homes.get(thread) != "hoi4.exe")}
        deciding = max((thread for thread in used if thread not in ours), key=used.get)
        game, collector, recorder = sum(used.values()) - sum(used[one] for one in ours), sum(used[one] for one in ours), late["beside"] - early["beside"]
        busy = [(b - a) / seconds for a, b in zip(early["busy"], late["busy"])]
        mask = apart.own if apart else next(iter(has))
        wanted = [count for at, count in load.wanted if early["at"] <= at <= late["at"]] or [count for _, count in load.wanted] or [sum(load.look()[0].values())]
        made = {"arm": arm, "save": Path(self.asked.save).name, "threads": self.threads, "fresh": self.asked.fresh, "first": first, "hours": len(whole), "seconds": seconds, "hour": hour,
                **{kind: statistics.fmean(some) if some else None for kind, some in lengths.items()}, "longest": max(whole), "first day": max(one for kind in warm.values() for one in kind),
                "deciding": used[deciding] / played * 1000, "waits": (seconds - used[deciding]) / played * 1000, "game": game / played * 1000, "collector": collector / played * 1000,
                "recorder": recorder / played * 1000, "recorder before": (early["beside"] - once) * 1000, "others": sum(busy) - (game + collector + recorder) / seconds, "wanted": statistics.fmean(wanted), "wanted most": max(wanted),
                "full": statistics.fmean(one for i, one in enumerate(busy) if mask >> i & 1), "full computer": statistics.fmean(busy),
                "said": said_between(early["said"], late["said"]) if flavour else None, "private MiB": self.game.counts()["private MiB"], "faults": (late["faults"] - early["faults"]) % 2 ** 32 / played, "lengths": [round(one, 2) for one in whole]}
        if flavour:
            made.update(folder=self.folder.name, session=self.game.session_id(), begun=begun, through=self.present()["hour"])
            self.go(flavour)
            made["said"] = merge_final(made["said"], own_words(self.status()))
            if arm not in CAUSES and any(one in CAUSES for one in self.arms):
                self.expect(not made["said"]["lost"], f"{arm}: nothing was asked of the library, and it left nothing out: {made['said']['lost']} hours lost", stop=True)
        return made

    def cause_of(self, arm):
        """The event that a build for the experiment looks for when it comes into the game. Nobody else may have one."""
        k = c.WinDLL("kernel32", use_last_error=True)
        k.CreateEventW.restype, k.CreateEventW.argtypes, k.CloseHandle.argtypes = w.HANDLE, [c.c_void_p, w.BOOL, w.BOOL, w.LPCWSTR], [w.HANDLE]
        if self.cause:
            let_go_there(self.game.process, self.cause)
            k.CloseHandle(self.cause)
        self.cause = k.CreateEventW(None, True, False, f"Local\\battleplan-cause-{CAUSES[arm]}") if arm in CAUSES else None
        # One that is there already would make the library leave something out in a stretch that asks for nothing.
        k.OpenEventW.restype, k.OpenEventW.argtypes = w.HANDLE, [w.DWORD, w.BOOL, w.LPCWSTR]
        left = [name for name, number in CAUSES.items() if name != arm and k.OpenEventW(0x100000, False, f"Local\\battleplan-cause-{number}")]
        self.expect(not left, f"nobody holds the event of another arm: {left}", stop=True)
        return self.cause

    @staticmethod
    def obeys(cause):
        k = c.WinDLL("kernel32")
        k.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
        return k.WaitForSingleObject(cause, 0) == 0

    def arrival(self, arm):
        """The recorder comes while the game plays at top speed. By how much the hours from then on are longer than those before, in all, and
        the longest of them."""
        self.doing, self.arm = f"{arm} comes while the game runs", arm
        self.cause_of(arm)
        watch = Hours(self.game, self.at, dict)
        watch.start()
        self.pause(False)
        begun = self.present()["hour"]
        self.wait(lambda: self.hour() >= begun + 2 * DAY, 300, "two days are played before it comes")
        came = time.perf_counter_ns()
        if ARMS[arm] and not self.attach(ARMS[arm], name=f"{arm} comes"):
            raise Stop(f"{arm} doesn't record: {self.complaint()}")
        there = self.present()["hour"]
        self.wait(lambda: self.hour() >= there + 2 * DAY, 300, "two days are played with it")
        self.pause(True)
        watch.end()
        spans = [((then - at) / 1e6 / (following - hour), then > came) for (hour, at), (following, then) in zip(watch.starts, watch.starts[1:]) if following % DAY > 1]
        usual = statistics.median([one for one, later in spans if not later][1:])
        after = [one for one, later in spans[:-1] if later]
        if ARMS[arm]:
            self.go(ARMS[arm])
        return {"arm": arm, "usual": usual, "longest": max(after), "longer": sum(one - usual for one in after if one > 2 * usual), "hours": len(after)}

    def note(self, made):
        with open(self.lines, "a", encoding="utf-8") as out:
            out.write(json.dumps(made) + "\n")

    def rounds(self, threads):
        """Rounds on so many threads, as many as go into the time. One that might not end in it isn't begun."""
        rows, begun, longest = orders(len(self.arms)), time.monotonic(), 0
        if not self.asked.fresh:
            self.fence_all(threads)
        for number in range(self.asked.rounds):
            started = time.monotonic()
            if number and started - begun + longest * 1.1 > self.asked.minutes * 60:
                self.say(f"INFO the time is over after {number} rounds of {self.asked.rounds}")
                break
            for place, which in enumerate(rows[number % len(rows)]):
                if self.asked.fresh:
                    self.end()
                    self.new_game()
                    self.fence_all(threads)
                made = self.stretch(self.arms[which], self.asked.hours) | {"run": self.out.name, "round": number, "place": place}
                self.note(made)
                self.say(f"INFO round {number + 1}, {made['arm']:5} {1000 / made['hour']:6.2f} hours a second, {made['hour']:7.2f} ms an hour, the longest {made['longest']:.0f}; the deciding thread worked {made['deciding']:.2f}; "
                         f"game {made['game']:.1f}, collector {made['collector']:.2f}, recorder {made['recorder']:.2f} ms of processors, and {made['recorder before']:.0f} once in the days before; others wanted {made['wanted']:.1f} threads and got {made['others']:.1f}, the game's were {made['full'] * 100:.0f} % busy")
            longest = max(longest, time.monotonic() - started)

    def play_all(self, _):
        self.tell_recorders(*dict.fromkeys(ARMS[arm] for arm in self.arms if ARMS[arm]), own=True)
        if not self.asked.fresh:
            self.new_game()
        self.warm_recorders()
        for threads in map(int, str(self.asked.threads).split(",")):
            self.rounds(threads)
        if any(arm in CAUSES for arm in self.arms):
            self.say("ALL ARMS PLAYED")
        for line in judge(read([self.lines])):
            self.say(line)
            if line.startswith("FAIL ours lost "):
                self.bad += 1
        for _ in range(self.asked.arrivals):
            for arm in self.arms:
                if arm != "again" and arm not in CAUSES and arm not in APART:
                    made = self.arrival(arm)
                    self.note({"arrival": made})
                    self.say(f"INFO {arm} comes while the game runs: the longest hour {made['longest']:.1f} ms, usual {made['usual']:.1f}; {made['longer']:.1f} ms lost in long hours in all")


def spread(values):
    """The mean and its 95 % interval."""
    mean = statistics.fmean(values)
    if len(values) < 2:
        return mean, -math.inf, math.inf
    half = (T95[len(values) - 2] if len(values) - 2 < len(T95) else 2.0) * statistics.stdev(values) / math.sqrt(len(values))
    return mean, mean - half, mean + half


def read(paths):
    return [one for path in paths for one in map(json.loads, Path(path).read_text(encoding="utf-8").splitlines()) if "arrival" not in one]


def usable(a, b):
    """Whether everybody else wanted about as much in both halves of a pair."""
    more, less = max(a["wanted"], b["wanted"]), min(a["wanted"], b["wanted"])
    return more - less <= max(1.0, more / 4)


def judge(stretches):
    """What the rounds show, in lines, for each save and each number of threads."""
    lines = []
    for save, threads in dict.fromkeys((one["save"], one["threads"]) for one in stretches):
        lines += judge_one(f"{save} on {threads} threads", [one for one in stretches if (one["save"], one["threads"]) == (save, threads)])
    return lines or ["NOT SHOWN anything: no stretch was played"]


def judge_one(where, stretches):
    rounds = {}
    for one in stretches:
        rounds.setdefault((one["run"], one["round"]), {})[one["arm"]] = one
    of = {arm: [one for one in stretches if one["arm"] == arm] for arm in ARMS}
    lines = [f"== {where}: {len(rounds)} rounds. The computer was {min(one['full computer'] for one in stretches) * 100:.0f} to {max(one['full computer'] for one in stretches) * 100:.0f} % busy, the game's threads {min(one['full'] for one in stretches) * 100:.0f} to "
             f"{max(one['full'] for one in stretches) * 100:.0f} %; others wanted {min(one['wanted'] for one in stretches):.1f} to {max(one['wanted'] for one in stretches):.1f} threads"]
    for arm, some in of.items():
        if not some:
            continue
        speeds, longest = [1000 / one["hour"] for one in some], [one["longest"] for one in some]
        nights, months = ([one[kind] for one in some if one[kind] is not None] for kind in ("midnight", "month"))
        lines.append(f"INFO {arm:5} {1000 / statistics.fmean(one['hour'] for one in some):6.2f} hours a second ({min(speeds):.2f} to {max(speeds):.2f}), {statistics.fmean(one['hour'] for one in some):.2f} ms an hour; the longest hour of a stretch {statistics.median(longest):.0f} ms "
                     f"({min(longest):.0f} to {max(longest):.0f}), on the first day {statistics.median(one['first day'] for one in some):.0f}; around midnight {statistics.fmean(nights):.1f}{f', around the end of a month {statistics.fmean(months):.1f}' if months else ''} ms; "
                     f"game {statistics.fmean(one['game'] for one in some):.1f}, collector {statistics.fmean(one['collector'] for one in some):.2f}, recorder {statistics.fmean(one['recorder'] for one in some):.2f} ms of processors an hour")
        if words := [one["said"] for one in some if one["said"]]:
            timed = [one["hooks_ms"] for one in words if one["hooks_ms"] is not None]
            lost, late = max(one["lost"] for one in words), max(one["late"] for one in words)
            lines.append(f"INFO {arm} says of itself: {statistics.fmean(one['calls'] for one in words):.0f} hooked calls an hour, {f'{statistics.fmean(timed):.3f} ms in them' if timed else 'not timed'}, {statistics.fmean(one['waited_ms'] for one in words):.3f} ms at the gate, "
                         f"{statistics.fmean(one['capture_ms'] for one in words):.3f} ms a capture, the longest wait {max(one['longest_ms'] for one in words):.1f} ms")
            lines.append(f"{'FAIL' if arm == 'ours' and (lost or late) else 'INFO'} {arm} lost {lost} hours in the worst stretch, and was late for {late}")
    found = {}
    for a, b in PAIRS:
        both = [(key, one[a], one[b]) for key, one in rounds.items() if a in one and b in one]
        good = [(one, other) for _, one, other in both if usable(one, other)]
        for (run, number), one, other in both:
            if not usable(one, other):
                lines.append(f"INFO UNUSABLE {a} and {b} of round {number + 1} in {run}: others wanted {one['wanted']:.1f} threads, then {other['wanted']:.1f}")
        for what, words in (("hour", "ms an hour"), ("deciding", "ms of work of the deciding thread"), ("midnight", "ms an hour around midnight"), ("longest", "ms in the longest hour")):
            some = [one[what] - other[what] for one, other in good if one[what] is not None and other[what] is not None]
            if some:
                mean, low, high = found[a, b, what] = spread(some)
                interval = f"95 % from {low:+.2f} to {high:+.2f}" if len(some) > 1 else "one pair has no interval"
                lines.append(f"INFO {a} - {b}: {mean:+.2f} {words}, {interval}, the pairs from {min(some):+.2f} to {max(some):+.2f}; {len(some)} of {len(both)} pairs")
            every = [one[what] - other[what] for _, one, other in both if one[what] is not None and other[what] is not None]
            if len(every) > len(some):
                mean, low, high = spread(every)
                lines.append(f"INFO {a} - {b}, the unusable pairs as well, which decide nothing here: {mean:+.2f} {words}, 95 % from {low:+.2f} to {high:+.2f}, the pairs from {min(every):+.2f} to {max(every):+.2f}; {len(every)} pairs")
    nothing = (0.0, -math.inf, math.inf)
    if of["again"]:
        control = found.get(("again", "none", "hour"), nothing)
        lines.append(f"{'NOT SHOWN' if math.isinf(control[2]) else 'PASS' if control[1] <= 0 <= control[2] else 'FAIL'} the control, nothing against nothing, holds 0")
    for what, words in (("hour", "costs the game less time"), ("longest", "makes the longest hour less long")) if of["ours"] and of["today"] else ():
        both = found.get(("ours", "today", what), nothing)
        lines.append(f"{'PASS' if both[2] < 0 else 'FAIL' if both[1] > 0 else 'NOT SHOWN'} ours {words} than today's: {both[0]:+.2f} ms, {both[1]:+.2f} to {both[2]:+.2f}")
    lines += table_of_causes(rounds) if any(of[arm] for arm in CAUSES) else []
    ours, today = found.get(("ours", "none", "hour"), nothing), found.get(("today", "none", "hour"), nothing)
    if of["ours"] and of["none"]:
        # The user, 26 December 2026: "It must be under 5%", on four threads and with everything of ours in it.
        plain = sum(one["hour"] for one in of["none"]) / len(of["none"])
        limit = 0.05 * plain
        lines.append(f"{'PASS' if ours[2] < limit else 'FAIL' if ours[1] >= limit else 'NOT SHOWN'} ours slows an hour by less than 5 %: {ours[0] / plain * 100:+.1f} %, {ours[1] / plain * 100:+.1f} to {ours[2] / plain * 100:+.1f}; an hour without a recorder takes {plain:.2f} ms")
    if of["ours"] and of["today"] and of["none"]:
        goal = [max(0.0, one) / 100 for one in today]
        lines.append(f"{'PASS' if ours[2] <= goal[1] and goal[1] > 0 else 'FAIL' if ours[1] > goal[2] else 'NOT SHOWN'} ours costs a hundredth of today's: ours {ours[0]:+.2f} ms an hour, {ours[1]:+.2f} to {ours[2]:+.2f}; a hundredth is {goal[0]:.3f}, {goal[1]:.3f} to {goal[2]:.3f}")
    return lines


def let_go_there(process, event):
    """Closes the handles that another program still has of an event of ours: the library that was in the game may have gone without closing its own, and the event would live on by its name."""
    k, base = c.WinDLL("kernel32", use_last_error=True), c.WinDLL("kernelbase")
    k.OpenProcess.restype = k.GetCurrentProcess.restype = w.HANDLE
    k.DuplicateHandle.argtypes = [w.HANDLE, w.HANDLE, w.HANDLE, c.POINTER(w.HANDLE), w.DWORD, w.BOOL, w.DWORD]
    k.GetProcessHandleCount.argtypes, k.CloseHandle.argtypes, base.CompareObjectHandles.argtypes = [w.HANDLE, c.POINTER(w.DWORD)], [w.HANDLE], [w.HANDLE, w.HANDLE]
    there, count, own, closed = k.OpenProcess(0x0440, False, process), w.DWORD(), k.GetCurrentProcess(), 0
    k.GetProcessHandleCount(there, c.byref(count))
    # Handles are multiples of four, and a program that has closed many has some beyond its count.
    for number in range(4, 16 * count.value + 0x4000, 4):
        here = w.HANDLE()
        if k.DuplicateHandle(there, number, own, c.byref(here), 0, False, 2):
            is_it = base.CompareObjectHandles(here, event)
            k.CloseHandle(here)
            closed += bool(is_it and k.DuplicateHandle(there, number, None, None, 0, False, 1))
    k.CloseHandle(there)
    return closed


def table_of_causes(rounds):
    """What each part of our work costs an hour. Only rounds that hold every arm of the sum and in which others wanted about as much all the while: so the lines add up, whatever a round was like."""
    arms = ["none", *(a for a, _, _ in STEPS)]
    whole = [one for one in rounds.values() if all(arm in one for arm in arms)]
    good = [one for one in whole if all(usable(one[a], one["none"]) for a in arms)]
    if not good:
        return [f"NOT SHOWN what slows the game: none of {len(rounds)} rounds holds every arm of the sum under the same load"]
    lines = [f"TABLE of causes, ms an hour, {len(good)} of {len(whole)} whole rounds; `works`: the deciding thread, `game`: all of the game's own threads"]
    for a, b, what in (*STEPS, ("ours", "none", "ALL OF IT"), *ASIDE):
        some = [one for one in good if a in one and b in one and usable(one[a], one[b])]
        if some:
            (mean, low, high), works, game = spread([one[a]["hour"] - one[b]["hour"] for one in some]), statistics.fmean(one[a]["deciding"] - one[b]["deciding"] for one in some), statistics.fmean(one[a]["game"] - one[b]["game"] for one in some)
            lines.append(f"TABLE {mean:+6.2f} ({low:+.2f} to {high:+.2f}), works {works:+.2f}, game {game:+.2f}   {what} ({a} - {b}, {len(some)} rounds)")
    return lines


def play(asked):
    import tickets
    if "game" not in tickets.held():
        raise SystemExit("Only under the game's ticket: python tools/blood.py ticket game --why ... -- python pace.py run ...")
    if "-" in str(Path(asked.profiles).resolve()):
        raise SystemExit("The game splits its arguments at hyphens: name a folder without one for --profiles.")
    if asked.hours % DAY:
        raise SystemExit("--hours counts whole days: a multiple of 24.")
    run = Pace(asked)
    try:
        run.play_all(None)
    except Exception as why:
        run.bad += 1
        run.say(f"STOP {f'after {asked.limit} minutes everything we started was ended' if run.late else why if isinstance(why, Stop) else repr(why)} (in: {run.doing})")
        with contextlib.suppress(OSError):
            if run.game and run.game.running():
                run.game.dump(run.out / "game.dmp")
        if run.lines.is_file():
            for line in judge(read([run.lines])):
                run.say(line)
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()
    result = shared_hours(run)
    if run.bad:
        result = first_runs.Outcome.FAIL
    run.say(f"{result.label} pace. {run.result}")
    return result


def shared_hours(run):
    """Keep unanswered shared hours distinct from a failed comparison."""
    import whole_game
    parity = run.made / "parity_z4.exe"
    try:
        if not parity.is_file():
            raise Stop(f"missing judge {parity}")
        order = run.out / "pace.jsonl"
        if not order.is_file() or not (plays := read([order])):
            raise Stop("missing pace play order")
        if not any(ARMS[one["arm"]] for one in plays):
            run.say("INFO control stretches only, no recording requested")
            return first_runs.Outcome.PASS
        if any(one["arm"] in CAUSES for one in plays):
            run.say("INFO arms that leave hours out on purpose: no shared hours are compared")
            return first_runs.Outcome.PASS
        if not (run.out / "sessions").is_dir():
            raise Stop("missing pace sessions")
        pairs = whole_game.discover_shared_pairs(run.out, lambda path: whole_game.read_span(parity, path, run.say))
        if not pairs:
            run.say("INFO no adjacent recorded stretches in one game, checked each recording separately")
            return first_runs.Outcome.PASS
        result, lines = whole_game.run_shared_pairs(pairs, parity, run.out / "shared_hours.txt")
    except (Stop, RuntimeError, ValueError, KeyError, OSError, subprocess.TimeoutExpired) as why:
        run.say(f"FAIL comparing shared hours: {why}")
        return first_runs.Outcome.FAIL
    for line in lines:
        run.say(line)
    return result


PRETENDS = """import ctypes, threading, time
hour = ctypes.c_int32(60760104)
def helper():
    while True: sum(range(2000)); time.sleep(0.004)
threading.Thread(target=helper, daemon=True).start()
print(ctypes.addressof(hour), flush=True)
input()
end = time.perf_counter()
while True:
    end += 0.030 if (hour.value + 1) % 24 == 0 else 0.010
    while time.perf_counter() < end: pass
    hour.value += 1
"""


KEEPS = """import ctypes
k = ctypes.WinDLL("kernel32"); k.OpenEventW.restype = ctypes.c_void_p
print(bool(k.OpenEventW(2, False, "Local\\\\battleplan-check")), flush=True)
input()
"""


def lets_go(job):
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateEventW.restype, k.OpenEventW.restype, k.OpenEventW.argtypes, k.CloseHandle.argtypes = w.HANDLE, w.HANDLE, [w.DWORD, w.BOOL, w.LPCWSTR], [w.HANDLE]
    name = "Local\\battleplan-check"
    event = k.CreateEventW(None, True, False, name)
    child = subprocess.Popen([sys.executable, "-c", KEEPS], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    job.assign(int(child._handle))
    has = child.stdout.readline().strip() == "True"
    closed = let_go_there(child.pid, event)
    k.CloseHandle(event)
    gone = not k.OpenEventW(0x100000, False, name)
    child.kill()
    return has and closed == 1 and gone


FOUR = """import sys, threading
def run():
    while True: sum(range(2000))
for _ in range(3): threading.Thread(target=run, daemon=True).start()
print(threading.get_native_id(), flush=True)
run()
"""


def keeps_apart(job):
    """Another program's threads on two halves of the computer: one that counts as ours runs only on the other half, also when it has asked for processors of the game's by itself."""
    k = c.WinDLL("kernel32", use_last_error=True)
    child = subprocess.Popen([sys.executable, "-c", FOUR], stdout=subprocess.PIPE, text=True)
    job.assign(int(child._handle))
    first = int(child.stdout.readline())
    fence(child.pid, 4)
    seen = Load(child.pid, lambda: {os.getpid()}, None)
    apart = Apart(child.pid, [], 4, lambda thread: thread == first)
    apart.find(seen.look()[1])
    k.OpenThread.restype = w.HANDLE
    k.SetThreadSelectedCpuSets.argtypes, k.GetThreadGroupAffinity.argtypes = [w.HANDLE, c.c_void_p, w.ULONG], [w.HANDLE, c.c_void_p]
    handle, sets = k.OpenThread(0x0C60, False, first), (w.ULONG * 1)(0x100 + apart.own.bit_length() - 1)
    asked = k.SetThreadSelectedCpuSets(handle, sets, 1)
    before = seen.busy()
    time.sleep(1.0)
    busy = [b - a for a, b in zip(before, seen.busy())]
    masks = {}
    for thread in seen.look()[1]:
        held, one = (c.c_uint64 * 2)(), k.OpenThread(0x0040, False, thread)
        k.GetThreadGroupAffinity(one, held)
        masks[thread] = held[0]
    cycles = c.c_uint64()
    k.QueryThreadCycleTime(handle, c.byref(cycles))
    ran = cycles.value
    time.sleep(0.5)
    k.QueryThreadCycleTime(handle, c.byref(cycles))
    apart.end()
    after = fence(child.pid, None)
    child.kill()
    return [(f"our threads are held to others than the game's: {[hex(one) for one in masks.values()]}", masks.get(first) == apart.others and sum(one == apart.own for one in masks.values()) >= 3 and not apart.failed),
            (f"and ours goes on although it asked for a processor of the game's (asked: {asked}); the other half was busy for {max(busy[i] for i in range(len(busy)) if apart.others >> i & 1):.2f} s of 1", cycles.value > ran and max(busy[i] for i in range(len(busy)) if apart.others >> i & 1) > 0.5),
            ("at the end the game has its own again", after == apart.own)]


def check(_=None):
    import random
    chance = random.Random(5)
    cases = []

    def made(costs, noise, count=6, wanted=lambda number, place: 20.0, arms=("none", "ours", "today"), lost=0, late=0):
        rows, found = orders(len(arms)), []
        for number in range(count):
            level = 40 + chance.gauss(0, 6)
            for place, which in enumerate(rows[number % len(rows)]):
                arm = arms[which]
                hour = level + 0.05 * (number * len(arms) + place) + costs.get(arm, 0) + chance.gauss(0, noise)
                found.append({"arm": arm, "save": "a", "threads": 16, "run": "run01", "round": number, "place": place, "hour": hour, "ordinary": hour, "midnight": hour, "month": None, "longest": hour * 3, "first day": hour * 4,
                              "deciding": hour * 0.9, "game": hour * 4, "collector": 0.0, "recorder": 0.0, "wanted": wanted(number, place), "full": 1.0, "full computer": 1.0,
                              "said": {"calls": 1, "samples": 0, "hooks_ms": None, "waited_ms": 0, "capture_ms": 0, "longest_ms": 0, "lost": lost, "late": late} if arm == "ours" else None})
        return found

    says = lambda lines, start, words: any(line.startswith(start) and words in line for line in lines)
    costs = {"hooks": 1, "told": 3.5, "ours": 5.6, "open": 4, "read-level": 4.5, "read-low": 3, "lines": 2, "stream": 1.5, "marks": 1, "apart": 2, "apart-recorder": 5}
    causes = judge(made(costs, 0.2, count=8, arms=("none", *CAUSES, *APART, "ours"), wanted=lambda number, place: 40.0 if (number, place) in ((2, 0), (3, 1)) else 20.0))
    told = {line.split("(")[-1].split(",")[0]: float(line.split()[1]) for line in causes if line.startswith("TABLE ") and " - " in line}
    adds_up = len(told) == 1 + len(STEPS) + len(ASIDE) and abs(sum(told[f"{a} - {b}"] for a, b, _ in STEPS) - told["ours - none"]) < 0.03 and all(abs(told[f"{a} - {b}"] - (costs.get(a, 0) - costs.get(b, 0))) < 0.6 for a, b, _ in (*STEPS, *ASIDE))
    cases.append((f"the causes are told apart and add up, without the round whose load changed: {told}", adds_up and any("7 of 8 whole rounds" in line for line in causes) and any("(ours - open, " in line for line in causes)))
    cases.append(("a run without such arms has no table of causes", not any(line.startswith("TABLE") for line in judge(made({"ours": 5}, 0.2)))))
    less, share = "ours costs the game less time than today's", "ours costs a hundredth of today's"
    fine, slow, dear = judge(made({"ours": 0.03, "today": 70}, 0.05)), judge(made({"ours": 90, "today": 7}, 3)), judge(made({"ours": 2, "today": 70}, 0.5))
    wrongly = sum(says(judge(made({"ours": 7, "today": 7}, noise)), "PASS", less) for noise in (1, 9) for _ in range(500)) / 1000
    jumps = judge(made({"today": 7}, 0.1, wanted=lambda number, place: 30.0 if (number, place) == (0, 0) else 20.0))
    both = judge(made({"ours": 14, "last": 24, "today": 30}, 0.1, count=4, arms=("none", "ours", "last", "today")))
    several = judge(made({}, 1, count=1) + [one | {"threads": 4} for one in made({}, 1, count=1)] + [one | {"run": "run02"} for one in made({}, 1, count=2)])
    cases += [("less than today's and a hundredth of it are shown", says(fine, "PASS", less) and says(fine, "PASS", share)), ("more than today's fails", says(slow, "FAIL", less) and says(slow, "FAIL", share)),
              ("a thirty-fifth is less than today's and no hundredth", says(dear, "PASS", less) and says(dear, "FAIL", share)),
              (f"where both cost the same, chance alone shows that ours costs less in {wrongly * 100:.1f} % of the runs, whatever the noise", wrongly <= 0.04),
              ("under 5 % slower is shown, and what is more fails", says(fine, "PASS", "less than 5 %") and says(slow, "FAIL", "less than 5 %")),
              ("a control that isn't 0 fails", says(judge(made({"again": 5}, 0.3, arms=("none", "again", "ours", "today"))), "FAIL", "the control")),
              ("a pair whose load changed is named and left out", sum("UNUSABLE" in line for line in jumps) == 2 and says(jumps, "INFO today - none", "5 of 6 pairs") and says(jumps, "INFO ours - today", "6 of 6 pairs")),
              ("two of ours in one run are told apart, and today's between them changes nothing", says(both, "INFO last - none: +2", "4 of 4 pairs") and says(both, "INFO ours - last: -", "4 of 4 pairs") and says(both, "PASS", less)),
              ("one round shows nothing", says(judge(made({"today": 50}, 1, count=1)), "NOT SHOWN", less)), ("an hour that ours lost fails", says(judge(made({}, 1, lost=1)), "FAIL", "ours lost 1 hours")),
              ("an hour that ours was late for fails", says(judge(made({}, 1, late=1)), "FAIL", "was late for 1")),
              ("runs are put together by save and threads", [line.split(". ")[0] for line in several if line.startswith("==")] == ["== a on 16 threads: 3 rounds", "== a on 4 threads: 1 rounds"]),
              ("the last threads are given", last_of(0xFFFF, 4) == 0xF000 and last_of(0xFF, 16) == 0xFF)]
    inside = sum((lambda found: found[1] <= 1 <= found[2])(spread([chance.gauss(1, 2) for _ in range(6)])) for _ in range(4000)) / 4000
    cases.append((f"the 95 % interval holds the truth {inside * 100:.1f} % of the time", 0.94 <= inside <= 0.96))
    for count in (3, 4, 5):
        rows = orders(count)
        behind = [(a, b) for row in rows for a, b in zip(row, row[1:])]
        cases.append((f"the orders of {count} arms are balanced", all(sorted(row) == list(range(count)) for row in rows) and len({behind.count(pair) for pair in set(behind)}) == 1 and len(set(behind)) == count * (count - 1)
                      and all(len({[row[place] for row in rows].count(arm) for arm in range(count)}) == 1 for place in range(count))))
    starts = [(60760055 + i, i * 10_000_000) for i in range(3)] + [(60760060, 70_000_000), (60760104, 510_000_000), (60760105, 540_000_000)]
    found = kinds(starts, 60760055, 60760105)
    cases.append(("hours are told apart, and those between two readings share the time", len(found["ordinary"]) == 44 and len(found["midnight"]) + len(found["month"]) == 6 and abs(sum(map(sum, found.values())) - 540) < 1e-6))
    early = {"hours": 10, "families": {"a": [100, 2, 900_000, 0], "b": [10, 1, 5_000, 0]}, "waited_ns": 1_000_000, "longest_ns": 5, "capture_ns": 0, "lost": 0, "late": 0}
    late = {"hours": 20, "families": {"a": [1100, 6, 900_800, 0], "b": [30, 1, 5_000, 0]}, "waited_ns": 11_000_000, "longest_ns": 5, "capture_ns": 0, "lost": 0, "late": 0}
    words = said_between(early, late)
    cases.append(("the dear first samples are not in a recorder's own words", abs(words["hooks_ms"] - 1020 * 200 / 10 / 1e6) < 1e-9 and words["waited_ms"] == 1.0 and words["calls"] == 102))
    after_go = merge_final(words, {"hours": 30, "longest_ns": 9_000_000, "lost": 2, "late": 3})
    cases.append(("lost and late hours from after go() are kept", after_go["lost"] == 2 and after_go["late"] == 3 and after_go["longest_ms"] == 9.0 and merge_final(None, {"hours": 30, "longest_ns": 0, "lost": 0, "late": 1})["late"] == 1))
    reckoned = [{**one, "families": {"a": [100 * i, i, 0, 500_000 * i]}} for i, one in enumerate((early, late), 1)]
    cases.append(("ours reckons its own time in hooks", said_between(*reckoned)["hooks_ms"] == 0.05))
    job = first_runs.ends_with_us()
    cases.append(("an event that another program has kept is gone when we let go of it", lets_go(job)))
    cases += [(what, ok) for what, ok in keeps_apart(job)]
    child = subprocess.Popen([sys.executable, "-c", PRETENDS], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    try:
        job.assign(int(child._handle))
        at = int(child.stdout.readline())
        process = first_runs.Game(child.pid)
        speed, threads = cycles_a_second(), Threads(child.pid, process.modules())
        load = Load(child.pid, lambda: {os.getpid()}, threads.find)
        threads.find(load.look()[1])
        cases.append(("a program is held to four threads", fence(child.pid, 4).bit_count() == 4 and fence(child.pid, 64) == fence(os.getpid(), 64)))
        watch = Hours(process, at, lambda: {"at": time.perf_counter_ns(), "cycles": threads.cycles(), "busy": load.busy()})
        watch.looks = {60760128: None, 60760224: None}
        watch.start()
        load.start()
        child.stdin.write("\n")
        child.stdin.flush()
        until = time.monotonic() + 30
        while not watch.looks[60760224] and time.monotonic() < until:
            time.sleep(0.05)
        watch.end()
        load.end()
        idler = subprocess.Popen([sys.executable, "-c", "print(flush=True)\nwhile True: pass"], stdout=subprocess.PIPE)
        job.assign(int(idler._handle))
        idler.stdout.readline()
        seen = [load.look()[0].get(idler.pid) for _ in range(20)]
        cases.append((f"a thread that wants a processor is counted, whether it has one or waits for it: {seen}", sum(bool(one) for one in seen) >= 18))
        cases.append(("others are looked at while the hours pass", len(load.wanted) >= 2 and len(load.busy()) == os.cpu_count()))
        a, b = watch.looks[60760128], watch.looks[60760224]
        took, lengths = (b["at"] - a["at"]) / 1e6 / 96, kinds(watch.starts, 60760128, 60760224)
        cycles = {thread: (used - a["cycles"][thread]) / speed * 1000 / 96 for thread, used in b["cycles"].items()}
        night, usual = max(lengths["midnight"] + lengths["month"]), statistics.median(lengths["ordinary"])
        print(f"INFO a pretended game: {took:.3f} ms an hour of 10.833, the longest at night {night:.2f}, usual {usual:.2f}, the busiest thread worked {max(cycles.values()):.3f}, {len(threads.open)} threads, {speed / 1e9:.3f} GHz")
        cases.append(("hours are timed from outside", abs(took - 10.8333) < 0.1 and abs(usual - 10) < 0.6 and 27 < night < 60 and len(lengths["ordinary"]) == 88))
        cases.append(("the busiest thread is the one that plays, and its work is no longer than the hour", 0.3 * took < max(cycles.values()) <= took * 1.02 and len(cycles) >= 2))
        threads.close()
    finally:
        job.terminate()
        child.wait(10)
    for what, ok in cases:
        print(f"{'PASS' if ok else 'FAIL'} pace: {what}", flush=True)
    return all(ok for _, ok in cases)


def main(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    played = verbs.add_parser("run")
    for name in ("--out", "--game", "--save", "--profiles"):
        played.add_argument(name, required=True)
    played.add_argument("--arms", default="none,ours,today")
    played.add_argument("--threads", default=str(os.cpu_count()))
    played.add_argument("--minutes", type=float, default=9)
    played.add_argument("--rounds", type=int, default=6)
    played.add_argument("--hours", type=int, default=5 * DAY)
    played.add_argument("--arrivals", type=int, default=0)
    played.add_argument("--fresh", action="store_true")
    played.add_argument("--raised", action="store_true")
    played.add_argument("--cdb")
    played.add_argument("--limit", type=float, default=60)
    played.set_defaults(other_save=None, clicks=None, steps=None, patience=45)
    judged = verbs.add_parser("judge")
    judged.add_argument("lines", nargs="+")
    verbs.add_parser("check")
    asked = parser.parse_args(words)
    if asked.verb == "judge":
        print("\n".join(judge(read(asked.lines))))
        return 0
    if asked.verb == "run":
        return play(asked)
    return 0 if check(asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
