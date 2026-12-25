"""A running program that holds blood/pkg/pace/native/pace.c and answers turns, for perf/pace.py."""
import contextlib
import ctypes
import itertools
import math
import os
import random
import shlex
import subprocess
import sys

from pace_judge import CORES, Failed

PROBE_LOOPS = 10_000
COUNT_STAGES, EMPTY_CACHE, SETTLED = 1, 2, 4
SHARES_A_CORE, TRIES = 1.5, 3
COUNTS_FOR_A_SECOND = "import os, sys, time\nos.sched_setaffinity(0, {int(sys.argv[1])})\nn, end = 0, time.perf_counter() + 1\nwhile time.perf_counter() < end:\n    for _ in range(20000): n += 1\nprint(n)"


@contextlib.contextmanager
def held_to(threads):
    """What is started meanwhile runs on the first so many processors, and never on another, not even while it loads."""
    if not threads:
        yield
    elif os.name == "nt":
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.GetCurrentProcess.restype = ctypes.c_void_p
        kernel.GetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_size_t), ctypes.POINTER(ctypes.c_size_t)]
        kernel.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        ours, mine, every = kernel.GetCurrentProcess(), ctypes.c_size_t(), ctypes.c_size_t()
        kernel.GetProcessAffinityMask(ours, ctypes.byref(mine), ctypes.byref(every))
        if not kernel.SetProcessAffinityMask(ours, mine.value & ((1 << threads) - 1)):
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            yield
        finally:
            kernel.SetProcessAffinityMask(ours, mine.value)
    else:
        mine = os.sched_getaffinity(0)
        os.sched_setaffinity(0, sorted(mine)[:threads])
        try:
            yield
        finally:
            os.sched_setaffinity(0, mine)


def threads_a_core():
    """2 where another processor shares its core with the first, 1 where none does: two on one core do together little more than
    one does alone, and in every try: a machine that is held up for a moment must not pass eight whole cores for four. What a rented
    machine says of itself is not relied on."""
    if os.name == "nt":
        return 2

    def done_by(*processors):
        ran = [subprocess.Popen([sys.executable, "-c", COUNTS_FOR_A_SECOND, str(one)], stdout=subprocess.PIPE, text=True) for one in processors]
        return sum(int(one.communicate()[0]) for one in ran)

    first, *others = sorted(os.sched_getaffinity(0))[:2 * CORES]
    return 2 if any(all(done_by(first, other) < SHARES_A_CORE * done_by(first) for _ in range(TRIES)) for other in others) else 1


def started_with(command):
    words = shlex.split(command) if isinstance(command, str) else list(command)
    return ["wine", *words] if os.name != "nt" and words[0].lower().endswith(".exe") else words


class Program:
    def __init__(self, command, threads=0):
        """Starts it. Several may be started before the first of them is `ready`: on a full computer that takes seconds each."""
        words = started_with(command)
        self.name = " ".join(words)
        self.start(words, threads)

    def ready(self):
        words = self.line().split()
        if words[:2] != ["pace", "5"]:
            raise Failed(f"{self.name} does not answer turns: {' '.join(words)}")
        self.hz = {"thread": float(words[2]), "wall": float(words[3])}
        if not self.hz["thread"]:
            raise Failed(f"{self.name}: the clock of a thread stands still here. Wine 12 is like that, Wine 9 is not")
        self.loops_a_ns, self.processors, self.cache = float(words[4]), int(words[5]), int(words[6])
        return self

    def start(self, words, threads):
        env = dict(os.environ)
        if threads:
            env["BLOOD_THREADS"] = env["RAYON_NUM_THREADS"] = str(threads)
        with held_to(threads):
            self.process = subprocess.Popen(words, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env)

    def line(self):
        line = self.process.stdout.readline()
        if not line:
            raise Failed(f"{self.name} ended with {self.process.wait()}")
        return line.rstrip("\n")

    def say(self, line):
        try:
            self.process.stdin.write(line + "\n")
            self.process.stdin.flush()
        except OSError:
            raise Failed(f"{self.name} ended with {self.process.wait()}") from None

    def turn(self, operation, at, warm, count, extra_ns=0.0, what="turn", marks=0, empty=False, settled=False, after=0):
        """The rounds of one turn, in nanoseconds, and what the program held afterwards. With "known" the harness in the program does
        work of its own whose size is known."""
        if empty and not self.cache:
            raise Failed(f"{self.name}: this computer does not say how large its cache is")
        self.say(f"{what} {operation} {at} {warm} {count} {extra_ns:.3f} {COUNT_STAGES * marks + EMPTY_CACHE * empty + SETTLED * settled} {after}")
        rounds, cycles = [], 1e9 / self.hz["thread"]
        while True:
            words = self.line().split()
            if words[0] == "sample":
                thread, wall, process, outside = map(int, words[1:5])
                sent, answer, behind = (None if word == "-" else word for word in words[8:11])
                rounds.append({"thread": thread * cycles, "wall": wall / self.hz["wall"] * 1e9, "process": process * cycles, "outside": outside * cycles, "card": float(words[5]), "awaited": float(words[6]), "cards": int(words[7]),
                               "sent": sent and int(sent), "answer": answer, "behind": behind and int(behind), "stages": [self.stage(word) for word in words[11:]]})
            elif words[0] == "done":
                if len(rounds) != count:
                    raise Failed(f"{self.name} did {warm + len(rounds)} rounds of {warm + count} that were asked for")
                return rounds, dict(zip(("committed", "private", "peak_committed", "peak_private", "card"), map(int, words[1:]), strict=True))
            else:
                raise Failed(f"{self.name} said {' '.join(words)}")

    def stage(self, word):
        names = ("wall", "alone", "ran", "before", "after", "busiest", "helpers", "timer", "waited", "gave_up")
        a_unit = {"wall": 1e9 / self.hz["wall"], "alone": 1e9 / self.hz["wall"], "timer": 1.0, "waited": 1, "gave_up": 1}
        return {name: int(count) * a_unit.get(name, 1e9 / self.hz["thread"]) for name, count in zip(names, word.split(":"), strict=True)}

    def probe(self):
        """Two readings of the clock in nanoseconds, and how much slower the processor is now than in the quickest try at the start."""
        self.say("probe")
        _, nothing, fixed = self.line().split()
        nothing, fixed = (int(cycles) / self.hz["thread"] * 1e9 for cycles in (nothing, fixed))
        return nothing, (fixed - nothing) * self.loops_a_ns / PROBE_LOOPS

    def end(self):
        try:
            self.say("end")
            self.process.wait(30)
        except (Failed, subprocess.TimeoutExpired):
            self.process.kill()
            self.process.wait()


def needs(stage, cores):
    """What a stage takes at least when so many cores are free, in nanoseconds: the thread's own work, and then what it waited for. A
    wait that a timer ended took as long as the timer, whatever others did meanwhile. Any other took as long as the helper that
    worked longest for it, or as all of them on so many cores; what the thread did beside them counts as one of them."""
    if not stage["waited"]:
        return stage["before"]
    if stage["timer"]:
        return stage["before"] + max(stage["after"], stage["timer"])
    return stage["before"] + max(stage["after"], stage["busiest"], (stage["after"] + stage["helpers"]) / cores)


def untold(stage):
    """How long the frame's thread waited in a stage without saying so: what passed until its wait began beyond what it ran, if it
    gave up the processor by itself. If it never did, only others kept it from working, and on a free computer they would not."""
    return max(0.0, stage["alone"] - stage["ran"]) if stage["gave_up"] else 0.0


def longer(stage, cores):
    """How much longer a wait took than what it was for."""
    return max(0.0, stage["wall"] - stage["alone"] - (needs(stage, cores) - stage["ran"])) if stage["waited"] else 0.0


def lengths(one, cores):
    """A round by every clock. Of a round with marks the chain, the time that passed in its stages and not while threads were
    counted, the waits that nobody told of, and how much longer the others took than what they were for. What they were for is the
    helpers' work and those sends to the card that the frame waited for. Any other send is done behind the clock and explains no wait:
    the chain and both sums of waits are together all that passed until the card had finished, but for what neighbours took.
    Of each stage the time that passed, what it needs and the work of all that counts in it, in microseconds, and whether it is a wait."""
    held = {name: round(one[name], 1) for name in ("thread", "wall", "process", "outside", "card", "awaited")} | {name: one[name] for name in ("behind", "cards", "sent")} | {"passed": round(one["wall"], 1)}
    if one["stages"]:
        held.update(untold=round(math.fsum(map(untold, one["stages"])), 1), longer=round(max(0.0, math.fsum(longer(stage, cores) for stage in one["stages"]) - one["awaited"]), 1), chain=round(math.fsum(needs(stage, cores) for stage in one["stages"]) + one["card"], 1), passed=round(math.fsum(stage["wall"] for stage in one["stages"]), 1),
                    stages=[[*(round(value / 1000, 1) for value in (stage["wall"], needs(stage, cores), stage["before"] + stage["after"] + stage["helpers"])), stage["waited"]] for stage in one["stages"]])
    return held


def orders(sides, seed):
    """Every order of the sides, each as often as its reverse, in an order that nothing else follows."""
    rng = random.Random(seed)
    every = [list(one) for one in itertools.permutations(sides)]
    while True:
        rng.shuffle(every)
        for one in every:
            yield one
            yield one[::-1]
