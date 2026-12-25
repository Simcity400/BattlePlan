"""How much a recorder slows the game down: ours, today's and none in turn, measured from outside and for all of them alike.

    python tools/blood.py ticket game --why "pace" -- python blood/parity/Z4/pace.py run --out OUT --game HOI4.EXE --save A.hoi4 --profiles DIR
        plays rounds. OUT is that of `game.py build`: bin_ship is ours, bin_today today's. When OUT has a bin_hundred, a build of ours that
        does all it costs the game a hundred times over, it plays too. Each run makes a folder run01, run02 .. with result.txt and
        pace.jsonl, a line for each stretch with everything that was measured.
    python blood/parity/Z4/pace.py judge RUN/pace.jsonl      says again what the stretches show. Starts nothing.
    python blood/parity/Z4/pace.py check                     tries all that needs no game. standin.py plays rounds with a program that only
        pretends to be the game.

One round holds each arm once: `none`, `again` (nothing in the game either: the control), `ours`, `hundred`, `today`. Every stretch goes the same
way: the game is paused, the recorder comes or nobody does, the game plays on at top speed, a day or two that nobody counts, then --hours
that count, from midnight to midnight, a pause, and the recorder goes. The order changes from round to round so that each arm stands
equally often in each place and behind each other one. With --fresh each stretch has a game of its own, from the same save: the very same
hours, at two minutes more for each. Without it all stretches follow each other in one game, so other load on the computer is the same
for neighbours, and what the campaign's own growth does cancels out over the orders.

What is measured, by Windows and by the game's own clock, never by a recorder:
  hour       from the change of the game's hour to the next, read from its memory twice a millisecond. This is what the user feels.
  deciding   the processor time of the thread that plays the hours, by its cycles; `waits` is the rest of the hour, in which it stood still.
  game       the processor time of all threads of the game that don't come from collector.dll; `collector` those that do; `recorder` the
             processes beside the game.
  others     how many processors everything else on the computer kept busy. A round whose stretches differ by more than --uneven is played again.
The recorders' own words (calls, sampled time in hooks, time at the gate) are kept beside it, as the difference between two status files
in the middle of the stretch: the sample of a thread's first call is not in it, which is hundreds of times dearer than the others.

What counts: the difference of each arm from the mean of `none` and `again` of its own round, over all rounds, with its 95 % interval.
"A hundred times less" is shown when `hundred` costs the game no more than `today`: the lower end of (today - hundred) lies above 0, and
the control holds 0. Whoever only divides two small numbers divides by noise."""
import argparse
import contextlib
import ctypes as c
from ctypes import wintypes as w
import json
import math
from pathlib import Path
import statistics
import subprocess
import sys
import threading
import time

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[2] / "tools" / "blood"), str(HERE.parents[2] / "tools" / "local")]
import game as first_runs
from game import DAY, Stop
import machine

ARMS = {"none": None, "again": None, "ours": "ship", "hundred": "hundred", "today": "today"}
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
        for thread, (handle, _) in self.open.items():
            if self.k.QueryThreadCycleTime(handle, c.byref(now)):
                used[thread] = now.value
        return used

    def close(self):
        for handle, _ in self.open.values():
            self.k.CloseHandle(handle)
        self.open = {}


def busy_seconds():
    idle, kernel, user = w.FILETIME(), w.FILETIME(), w.FILETIME()
    c.WinDLL("kernel32").GetSystemTimes(c.byref(idle), c.byref(kernel), c.byref(user))
    idle, kernel, user = ((one.dwHighDateTime << 32 | one.dwLowDateTime) / 1e7 for one in (idle, kernel, user))
    return kernel - idle + user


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
    thread goes before all others, the same for every arm: on a full computer it noticed the end of a stretch up to two hours late."""

    def __init__(self, game, at, look):
        super().__init__(daemon=True)
        self.game, self.at, self.look, self.starts, self.looks, self.over, self.why = game, at, look, [], {}, threading.Event(), None

    def run(self):
        k, last = c.WinDLL("kernel32"), None
        k.GetCurrentThread.restype, k.SetThreadPriority.argtypes = w.HANDLE, [w.HANDLE, c.c_int]
        k.SetThreadPriority(k.GetCurrentThread(), 15)
        while not self.over.is_set():
            try:
                hour = int.from_bytes(self.game.read(self.at, 4), "little", signed=True)
                if hour != last:
                    last = hour
                    self.starts.append((hour, time.perf_counter_ns()))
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
    by = {name: [one.get("calls") or 0, one.get("sampled_calls") or 0, one.get("sampled_detour_ns") or 0, one.get("capture_waits") or 0] for name, one in families.items()}
    return {"hours": status.get("hours") or 0, "families": by, "waited_ns": capture.get("writer_wait_ns") or 0, "longest_ns": capture.get("writer_wait_max_ns") or 0,
            "capture_ns": capture.get("beside_ns") or 0, "held": capture.get("held") or 0}


def said_between(early, late):
    """Calls, time in hooks and time at the gate for an hour. A family without a second sample gives the mean of all others' samples."""
    hours = late["hours"] - early["hours"]
    if hours <= 0:
        return None
    each = {name: [b - a for a, b in zip(early["families"].get(name, [0] * 4), late["families"][name])] for name in late["families"]}
    sampled, time_ns = sum(one[1] for one in each.values() if one[1]), sum(one[2] for one in each.values() if one[1])
    mean = time_ns / sampled if sampled else 0
    hooks = sum(one[0] * (one[2] / one[1] if one[1] else mean) for name, one in each.items() if name != "hourly")
    return {"hours": hours, "calls": sum(one[0] for one in each.values()) / hours, "samples": sampled, "hooks_ms": hooks / hours / 1e6 if sampled else None,
            "waited_ms": (late["waited_ns"] - early["waited_ns"]) / hours / 1e6, "capture_ms": (late["capture_ns"] - early["capture_ns"]) / hours / 1e6, "longest_ms": late["longest_ns"] / 1e6}


class Pace(first_runs.Run):
    def __init__(self, asked):
        super().__init__(asked)
        self.arms = [arm for arm in asked.arms.split(",") if ARMS[arm] is None or (self.made / f"bin_{ARMS[arm]}" / "collector.dll").is_file()]
        self.speed, self.at, self.lines = cycles_a_second(), None, self.out / "pace.jsonl"

    def find_hour(self):
        """Where the game keeps its hour: the only place near the clock that follows it through three changes."""
        places = None
        for _ in range(4):
            now = self.present()
            head = b"".join(self.part(now["game_state"] + 4096 * i) for i in range(4))
            here = {i for i in range(0, len(head) - 3, 4) if int.from_bytes(head[i:i + 4], "little", signed=True) == now["hour"]}
            places = here if places is None else places & here
            self.play(1)
        if not places:
            raise Stop("the game's hour can't be found in its memory")
        self.at = self.present()["game_state"] + min(places)
        self.say(f"INFO the game's hour lies {min(places):#x} bytes into its state ({len(places)} places follow it)")

    def part(self, at):
        try:
            return self.game.read(at, 4096)
        except OSError:
            return bytes(4096)

    def listed(self):
        return [entry.thread for entry in self.game._each(4, first_runs.ThreadEntry(), self.game.k.Thread32First, self.game.k.Thread32Next) if entry.process == self.game.process]

    def new_game(self):
        self.doing = "starting the game"
        self.launch()
        self.find_hour()

    def go(self, flavour):
        self.detach(flavour)
        self.wait(lambda: self.recorder.poll() is not None, 900, "the recorder has ended behind its collector")
        self.keep_for_later()
        self.expect(not any(name.lower() == "collector.dll" for name, *_ in self.game.modules()), "the DLL has left the game", stop=True)
        self.expect(not first_runs.changes(self.code, self.game.code()), "every byte of the game's code is its own", stop=True)
        self.recorder = None

    def stretch(self, arm, hours):
        """One stretch, from a paused game to a paused game."""
        self.doing = f"a stretch of {arm}"
        flavour = ARMS[arm]
        if flavour and not self.attach(flavour, name=arm):
            raise Stop(f"{arm} doesn't record: {self.complaint()}")
        if any(name.lower() == "collector.dll" for name, *_ in self.game.modules()) != bool(flavour):
            raise Stop(f"{arm}: the wrong DLL is in the game, or none")
        threads = Threads(self.game.process, self.game.modules())
        threads.find(self.listed())
        beside = self.recorder_job if flavour else None

        def look():
            return {"at": time.perf_counter_ns(), "cycles": threads.cycles(), "busy": busy_seconds(), "beside": beside.usage()[0] if beside else 0.0,
                    "said": own_words(self.status()) if flavour else None}

        first = (self.present()["hour"] + DAY + DAY - 1) // DAY * DAY
        watch = Hours(self.game, self.at, look)
        watch.looks = {first: None, first + hours: None}
        watch.start()
        self.pause(False)
        self.wait(lambda: watch.why or watch.looks[first + hours], 120 + hours, f"{hours} hours are played")
        self.pause(True)
        watch.end()
        if watch.why:
            raise Stop(f"the game's hour can't be read any more: {watch.why}")
        threads.find(self.listed())
        homes = {thread: home for thread, (_, home) in threads.open.items()}
        threads.close()
        early, late = watch.looks[first], watch.looks[first + hours]
        played, seconds = late["hour"] - early["hour"], (late["at"] - early["at"]) / 1e9
        used = {thread: (cycles - early["cycles"].get(thread, 0)) / self.speed for thread, cycles in late["cycles"].items()}
        ours = {thread for thread in used if homes.get(thread) == "collector.dll"}
        deciding = max((thread for thread in used if thread not in ours), key=used.get)
        game, collector, recorder = sum(used.values()) - sum(used[one] for one in ours), sum(used[one] for one in ours), late["beside"] - early["beside"]
        lengths = kinds(watch.starts, first, first + hours)
        whole = [one for kind in ("ordinary", "midnight") for one in lengths[kind]]
        made = {"arm": arm, "first": first, "hours": played, "hour": statistics.fmean(whole), **{kind: statistics.fmean(some) if some else None for kind, some in lengths.items()},
                "deciding": used[deciding] / played * 1000, "waits": (seconds - used[deciding]) / played * 1000, "game": game / played * 1000, "collector": collector / played * 1000,
                "recorder": recorder / played * 1000, "others": (late["busy"] - early["busy"] - game - collector - recorder) / seconds,
                "said": said_between(early["said"], late["said"]) if flavour else None, "private MiB": self.game.counts()["private MiB"],
                "lengths": [round(one, 2) for one in whole]}
        if flavour:
            self.go(flavour)
        return made

    def arrival(self, arm):
        """The recorder comes while the game plays at top speed. By how much the hours from then on are longer than those before, in all, and
        the longest of them."""
        self.doing = f"{arm} comes while the game runs"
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

    def rounds(self):
        rows, good, number = orders(len(self.arms)), 0, 0
        while good < self.asked.rounds and number < 2 * self.asked.rounds:
            blocks = []
            for place, which in enumerate(rows[number % len(rows)]):
                if self.asked.fresh:
                    self.end()
                    self.new_game()
                made = self.stretch(self.arms[which], self.asked.hours) | {"round": number, "place": place}
                blocks.append(made)
                self.say(f"INFO round {number + 1}, {made['arm']:7} {made['hour']:7.2f} ms an hour, the deciding thread worked {made['deciding']:.2f} and waited {made['waits']:.2f}; game {made['game']:.1f}, "
                         f"collector {made['collector']:.2f}, recorder {made['recorder']:.2f} ms of processors; others kept {made['others']:.1f} busy")
            loads = [one["others"] for one in blocks]
            even = max(loads) - min(loads) <= self.asked.uneven
            good, number = good + even, number + 1
            for one in blocks:
                self.note(one | {"even": even})
            if not even:
                self.say(f"INFO this round is played again: others kept {min(loads):.1f} to {max(loads):.1f} processors busy")

    def play_all(self, _):
        if not self.asked.fresh:
            self.new_game()
        self.rounds()
        for line in judge(read(self.lines)):
            self.say(line)
        for _ in range(self.asked.arrivals):
            for arm in self.arms:
                if arm != "again":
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


def read(path):
    return [one for one in map(json.loads, Path(path).read_text(encoding="utf-8").splitlines()) if "arrival" not in one]


def told(name, found, unit="ms an hour"):
    return f"{name}: {found[0]:+.3f} {unit}, 95 % from {found[1]:+.3f} to {found[2]:+.3f}"


def judge(stretches):
    """What the rounds show, in lines. Uneven rounds are left out; that was decided by the load alone."""
    by_round = {}
    for one in stretches:
        if one["even"]:
            by_round.setdefault(one["round"], {})[one["arm"]] = one
    arms = {arm for one in stretches for arm in (one["arm"],)}
    rounds = [one for one in by_round.values() if set(one) == arms and {"none", "again"} <= set(one)]
    lines = [f"INFO {len(rounds)} even rounds of {len({one['round'] for one in stretches})}"]
    if len(rounds) < 3:
        return [*lines, "NOT SHOWN anything: fewer than three even rounds"]

    def against(arm, what):
        return [one[arm][what] - (one["none"][what] + one["again"][what]) / 2 for one in rounds]

    def pair(a, b, what):
        return spread([one[a][what] - one[b][what] for one in rounds])

    alone = statistics.fmean((one["none"]["hour"] + one["again"]["hour"]) / 2 for one in rounds)
    lines.append(f"INFO alone the game takes {alone:.2f} ms an hour, {1000 / alone:.1f} hours a second")
    control = pair("again", "none", "hour")
    holds = control[1] <= 0 <= control[2]
    lines.append(f"{'PASS' if holds else 'FAIL'} the control, nothing against nothing, holds 0: {told('again - none', control)}")
    for arm in ("ours", "hundred", "today"):
        if arm not in arms:
            continue
        for what in ("hour", "ordinary", "midnight", "deciding", "waits", "game"):
            found = spread(against(arm, what)) if all(one[a][what] is not None for one in rounds for a in (arm, "none", "again")) else None
            if found:
                share = f", {found[0] / alone * 100:+.2f} % of an hour alone" if what == "hour" else ""
                lines.append(f"INFO {told(f'{arm}, {what}', found)}{share}")
        for what in ("collector", "recorder"):
            lines.append(f"INFO {arm}, {what}: {statistics.fmean(one[arm][what] for one in rounds):.3f} ms of processors an hour")
        words = [one[arm]["said"] for one in rounds if one[arm]["said"]]
        if words:
            timed = [one["hooks_ms"] for one in words if one["hooks_ms"] is not None]
            lines.append(f"INFO {arm} says of itself: {statistics.fmean(one['calls'] for one in words):.0f} hooked calls an hour, {f'{statistics.fmean(timed):.3f} ms in them' if timed else 'not timed'} "
                         f"({sum(one['samples'] for one in words)} samples),{statistics.fmean(one['waited_ms'] for one in words):.3f} ms at the gate, {statistics.fmean(one['capture_ms'] for one in words):.3f} ms a capture, the longest wait {max(one['longest_ms'] for one in words):.2f} ms")
    if "today" in arms:
        today = spread(against("today", "hour"))
        goal = today[0] / 100
        lines.append(f"INFO a hundredth of what today's costs is {goal * 1000:.0f} microseconds an hour")
        if "hundred" in arms:
            for what in ("hour", "deciding", "game"):
                found = pair("today", "hundred", what)
                shown = found[1] > 0 and (holds or what != "hour")
                lines.append(f"{'PASS' if shown else 'FAIL' if found[2] < 0 else 'NOT SHOWN'} ours a hundred times over costs less than today's once, by {what}: {told('today - hundred', found)}")
                if not shown and found[0] > 0:
                    sd = statistics.stdev([one["today"][what] - one["hundred"][what] for one in rounds])
                    lines.append(f"INFO about {math.ceil((2.2 * sd / found[0]) ** 2) + 2} rounds would show it")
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
            for line in judge(read(run.lines)):
                run.say(line)
    finally:
        run.watchdog.cancel()
        run.over.set()
        run.end()
    run.say(f"{'FAILED' if run.bad else 'Played to the end'}. {run.result}")
    return not run.bad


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


def check(_=None):
    import random
    chance = random.Random(5)
    cases = []

    def made(costs, noise, count=8, load=lambda place: 3.0, arms=("none", "again", "ours", "hundred", "today")):
        rows, found = orders(len(arms)), []
        for number in range(count):
            level = 20 + chance.gauss(0, 3)
            for place, which in enumerate(rows[number % len(rows)]):
                arm = arms[which]
                hour = level + 0.05 * (number * len(arms) + place) + costs.get(arm, 0) + chance.gauss(0, noise)
                found.append({"arm": arm, "round": number, "place": place, "even": True, "hour": hour, "ordinary": hour, "midnight": hour, "deciding": hour * 0.9, "waits": hour * 0.1, "game": hour * 4,
                              "collector": 0.0, "recorder": 0.0, "others": load(place), "said": None})
        return found

    says = lambda lines, start, words: any(line.startswith(start) and words in line for line in lines)
    fine = judge(made({"ours": 0.03, "hundred": 3, "today": 7}, 0.6))
    slow = judge(made({"ours": 0.2, "hundred": 20, "today": 7}, 0.6))
    skewed = judge(made({"again": 5, "ours": 0.03, "hundred": 3, "today": 7}, 0.3))
    words = "a hundred times over costs less than today's once, by hour"
    wrongly = sum(says(judge(made({"ours": 0.07, "hundred": 7, "today": 7}, noise)), "PASS", words) for noise in (1, 9) for _ in range(500)) / 1000
    cases += [("a hundredth is shown", says(fine, "PASS", words)), ("more than a hundredth fails", says(slow, "FAIL", words)),
              (f"where both cost the same, chance alone shows a hundredth in {wrongly * 100:.1f} % of the runs, whatever the noise", wrongly <= 0.04),
              ("a control that isn't 0 fails and shows nothing", says(skewed, "FAIL", "the control") and not says(skewed, "PASS", words)),
              ("two rounds show nothing", says(judge(made({}, 1, count=2)), "NOT SHOWN", "anything"))]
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
    early = {"hours": 10, "families": {"a": [100, 2, 900_000, 0], "b": [10, 1, 5_000, 0]}, "waited_ns": 1_000_000, "longest_ns": 5, "capture_ns": 0}
    late = {"hours": 20, "families": {"a": [1100, 6, 900_800, 1], "b": [30, 1, 5_000, 0]}, "waited_ns": 11_000_000, "longest_ns": 5, "capture_ns": 0}
    words = said_between(early, late)
    cases.append(("the dear first samples are not in a recorder's own words", abs(words["hooks_ms"] - 1020 * 200 / 10 / 1e6) < 1e-9 and words["waited_ms"] == 1.0 and words["calls"] == 102))
    job = first_runs.ends_with_us()
    child = subprocess.Popen([sys.executable, "-c", PRETENDS], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    try:
        job.assign(int(child._handle))
        at = int(child.stdout.readline())
        process = first_runs.Game(child.pid)
        speed, threads = cycles_a_second(), Threads(child.pid, process.modules())
        threads.find([entry.thread for entry in process._each(4, first_runs.ThreadEntry(), process.k.Thread32First, process.k.Thread32Next) if entry.process == child.pid])
        watch = Hours(process, at, lambda: {"at": time.perf_counter_ns(), "cycles": threads.cycles(), "busy": busy_seconds()})
        watch.looks = {60760128: None, 60760224: None}
        watch.start()
        child.stdin.write("\n")
        child.stdin.flush()
        until = time.monotonic() + 30
        while not watch.looks[60760224] and time.monotonic() < until:
            time.sleep(0.05)
        watch.end()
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
    played.add_argument("--arms", default=",".join(ARMS))
    played.add_argument("--rounds", type=int, default=10)
    played.add_argument("--hours", type=int, default=10 * DAY)
    played.add_argument("--uneven", type=float, default=2.0)
    played.add_argument("--arrivals", type=int, default=3)
    played.add_argument("--fresh", action="store_true")
    played.add_argument("--limit", type=float, default=150)
    played.set_defaults(other_save=None, clicks=None, steps=None, patience=45)
    judged = verbs.add_parser("judge")
    judged.add_argument("lines")
    verbs.add_parser("check")
    asked = parser.parse_args(words)
    if asked.verb == "judge":
        print("\n".join(judge(read(asked.lines))))
        return 0
    return 0 if {"run": play, "check": check}[asked.verb](asked) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
