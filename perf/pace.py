"""Times the Rust app and the Blood app against each other on a computer that is never quiet (Python 3.11+).

    python perf/pace.py run --rust COMMAND --blood COMMAND --operation N [--input N] [options] --out RAW.jsonl
    python perf/pace.py tell RAW.jsonl ..
    python perf/pace.py chain --program COMMAND --operation N [--input N] [--cores 4] [--wall]
    python perf/pace.py prove --program COMMAND [--card]
    python perf/pace.py table [--json] [--check]

A COMMAND starts a program that holds blood/pkg/pace/native/pace.c and answers its turns; what follows the program's name is
handed on. On Linux a program that ends in .exe is started with Wine.

`run` starts five programs at once and lets one of them work at a time: Rust, Blood, Rust again (the control), and Rust and
Blood with a little work added inside the clock. All do the same rounds on the same input, one after the other, and the
order changes from pair to pair so that each stands in each place equally often. Fresh programs are started twenty times,
because where a program lies in memory changes its speed for as long as it runs. A pair is one turn of each; a turn counts
as the mean of its rounds. Judged is one of these clocks, none of which goes on while others have the processor:
    thread   the cycles that the thread itself ran
    process  those of all threads of the program
    card     the time by the card's own clock
    frame    thread and card together: a turn of the app that ends its clock at the last send
    chain    what must run one after another on four cores, see below, and the card
What the neighbours still do to caches and to the processor's speed hits both sides alike.

Each start gives one figure: the mean of the ratios of its pairs (of their logarithms) without the lowest and the highest fifth.
The result is the mean over the starts, and its 95 percent interval is Student's over the starts, because pairs of the same
programs are not independent of each other. This rule was chosen on runs of a program against itself, before Rust and Blood
were paired for the first time. A run counts only if
    the answers of all five were equal in every round,
    the control's whole interval lies within 3 percent of 1,
    the added work is read back: 10 us within 2 us on both sides, or for a long operation a tenth of it within a fifth, on the
    card a tenth more layers,
    the clocks of all five go at the same rate within 2 percent (all are converted by the middle one), and no thread ran longer
    than the time that passed.
Otherwise it says so and ends with 3. The goal is met when the upper end of Blood against Rust is at most a tenth. With
`--at 95` each start gives the 95th percentile of all its rounds instead, for the rows that are judged by it.

The chain counts the threads at the marks that the program sets where one stage ends and the next begins, and adds up what a
computer with free cores would need: of each stage the busiest thread, or all threads divided by the cores, or the time that
the program itself asked a timer for, whichever is most. `chain` prints it for one program. It is the least that a free
computer needs: waking threads and uneven work come on top, up to 1.7 times in all where it was tried. So a goal in
milliseconds is met when the chain here, the card's time with it, stays below the goal, and on a machine that does nothing else
(perf/alone.py) the time that really passed does too, which `--wall` prints beside it.

An interval says how sure a figure is for the hour it was taken in. The same two programs came out 7 percent apart within
minutes, because other work beside them presses on the caches in another way. Whoever judges a row takes three runs at
different times, and the worst of them counts. A figure also belongs to one program and not to its source: a change elsewhere
in the program made untouched Blood code 1.46 times as fast, most likely because the compiler decides by the whole program
what it optimizes together. So the rows are judged on the finished app.

`prove` asks a program for work whose size is known (its operation 8, and 9 for the card) and checks every clock, the marks, the
rounds that only warm up, and the memory against it, and tries the judging on made-up runs.

Pairs and `prove` belong on Windows itself, where a thread's clock counts cycles. Under Wine it counts the nanoseconds that the
thread ran, and a machine whose speed changes makes them wander by several percent. The runs notice it and count for nothing.

`table` prints the 59 operations of perf/desktop-baseline.toml with what perf/operations.toml says of each.
"""
import argparse
import contextlib
import ctypes
import io
import itertools
import json
import math
import os
from pathlib import Path
import random
import shlex
import subprocess
import sys
import tempfile
import time
import tomllib

HERE = Path(__file__).resolve().parent
CLOCKS = ("thread", "wall", "process")
JUDGED = ("thread", "process", "card", "frame", "chain")
CORES = 4
PROBE_LOOPS = 10_000
CONTROL_WITHIN = 0.03
ADDED_US, ADDED_WITHIN_US = 10.0, 2.0
ADDED_SHARE, SHARE_WITHIN = 0.1, 0.2
LONG_US = 500.0
GOAL = 0.1
LEAST_STARTS = 5
SAME_RATE = 0.02
PAST_THE_WALL = 1.02


class Failed(Exception):
    pass


def limit(process, threads):
    """Keeps a program that was just started on the first processors."""
    if os.name == "nt":
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        if not kernel.SetProcessAffinityMask(int(process._handle), (1 << threads) - 1):
            raise ctypes.WinError(ctypes.get_last_error())
    else:
        os.sched_setaffinity(process.pid, {at for at in range(threads) if at < (os.cpu_count() or 1)})


class Program:
    """A running program that answers turns."""

    def __init__(self, command, threads=0):
        words = shlex.split(command) if isinstance(command, str) else list(command)
        if os.name != "nt" and words[0].lower().endswith(".exe"):
            words = ["wine", *words]
        env = dict(os.environ)
        if threads:
            env["BLOOD_THREADS"] = env["RAYON_NUM_THREADS"] = str(threads)
        self.name = " ".join(words)
        self.process = subprocess.Popen(words, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env)
        if threads:
            limit(self.process, threads)
        words = self.line().split()
        if words[:2] != ["pace", "1"]:
            raise Failed(f"{self.name} does not answer turns: {' '.join(words)}")
        self.hz = {"thread": float(words[2]), "wall": float(words[3]), "process": float(words[2])}
        self.loops_a_ns, self.processors = float(words[4]), int(words[5])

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

    def turn(self, operation, at, warm, count, extra_ns=0.0, marks=0):
        """The rounds of one turn, in nanoseconds, and what the program held afterwards."""
        self.say(f"turn {operation} {at} {warm} {count} {extra_ns:.3f} {marks}")
        rounds = []
        while True:
            words = self.line().split()
            if words[0] == "sample":
                held = {clock: int(words[1 + place]) / self.hz[clock] * 1e9 for place, clock in enumerate(CLOCKS)}
                held.update(answer=words[4], card=float(words[5]), stages=[self.stage(word) for word in words[6:]])
                rounds.append(held)
            elif words[0] == "done":
                names = ("committed", "private", "whole", "peak", "card", "card_shared")
                if len(rounds) != count:
                    raise Failed(f"{self.name} did {warm + len(rounds)} rounds of {warm + count} that were asked for")
                return rounds, dict(zip(names, map(int, words[1:]), strict=True))
            else:
                raise Failed(f"{self.name} said {' '.join(words)}")

    def stage(self, word):
        wall, own, busiest, total, timer = map(int, word.split(":"))
        thread = self.hz["thread"]
        return {"wall": wall / self.hz["wall"] * 1e9, "own": own / thread * 1e9, "busiest": busiest / thread * 1e9, "total": total / thread * 1e9, "timer": float(timer)}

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


def needs(one, cores):
    """What each stage of a round takes at least when so many cores are free, in nanoseconds."""
    return [max(stage["busiest"], stage["total"] / cores, stage["timer"]) for stage in one["stages"]]


def lengths(one, cores):
    """A round by every clock."""
    return {**{clock: round(one[clock], 1) for clock in CLOCKS}, "card": one["card"], "frame": round(one["thread"] + one["card"], 1),
            "chain": round(math.fsum(needs(one, cores)) + one["card"], 1)}


def median(values):
    ordered = sorted(values)
    middle = len(ordered) // 2
    return ordered[middle] if len(ordered) % 2 else (ordered[middle - 1] + ordered[middle]) / 2


def middle(values):
    """The mean without the lowest and the highest fifth."""
    ordered = sorted(values)
    cut = len(ordered) // 5
    return math.fsum(ordered[cut:len(ordered) - cut]) / (len(ordered) - 2 * cut)


def quantile(values, share):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(share * len(ordered)) - 1)]


def student(count):
    """How many standard errors a 95 percent interval reaches to each side with so many starts (Cornish and Fisher's series)."""
    z, free = 1.959964, count - 1
    return z + (z**3 + z) / (4 * free) + (5 * z**5 + 16 * z**3 + 3 * z) / (96 * free**2) + (3 * z**7 + 19 * z**5 + 17 * z**3 - 15 * z) / (384 * free**3)


def interval(groups):
    """The mean over the starts, each with the middle of its pairs, and its 95 percent interval."""
    if len(groups) < LEAST_STARTS:
        raise Failed(f"{len(groups)} starts are too few for an interval, it takes {LEAST_STARTS}")
    values = [middle(group) for group in groups]
    mean = math.fsum(values) / len(values)
    error = math.sqrt(math.fsum((value - mean) ** 2 for value in values) / (len(values) - 1) / len(values))
    return mean, mean - student(len(values)) * error, mean + student(len(values)) * error


def orders(sides, seed):
    """Every order of the sides, each as often as its reverse, in an order that nothing else follows."""
    rng = random.Random(seed)
    every = [list(one) for one in itertools.permutations(sides)]
    while True:
        rng.shuffle(every)
        for one in every:
            yield one
            yield one[::-1]


def run(options):
    commands = {"rust": options.rust, "blood": options.blood or options.rust, "control": options.rust}
    if not options.no_added:
        commands |= {"rust_added": options.rust, "blood_added": options.blood or options.rust}
    turns = orders(list(commands), options.seed)
    began = time.monotonic()
    more, marks = round(options.input * ADDED_SHARE), int(options.clock == "chain")
    with open(options.out, "w", encoding="utf-8") as raw:
        note = {"operation": options.operation, "input": options.input, "clock": options.clock, "at": options.at, "name": options.name, "began": time.strftime("%Y-%m-%d %H:%M"),
                "processors": os.cpu_count(), "cores": options.cores or CORES, "warm": options.warm, "count": options.count, "blood": options.blood is not None}
        raw.write(json.dumps(note) + "\n")
        for start in range(options.starts):
            programs = {}
            try:
                for side in next(turns):
                    programs[side] = Program(commands[side], options.cores * options.threads)
                rates = {side: programs[side].hz["thread"] for side in programs}
                for program in programs.values():
                    program.hz["thread"] = program.hz["process"] = median(list(rates.values()))
                probes = {side: programs[side].probe() for side in programs}
                first = {side: programs[side].turn(options.operation, options.input, options.warm, options.count, 0, marks)[0] for side in programs}
                added = {}
                for side in ("rust", "blood"):
                    length = median([lengths(one, note["cores"])[options.clock] for one in first[side]])
                    added[side] = ADDED_SHARE * length if options.added_share or length > LONG_US * 1000 else ADDED_US * 1000
                    if options.clock == "card":
                        added[side] = more / options.input * length if options.input else 0
                raw.write(json.dumps({"start": start, "probes": probes, "rates": rates, "added_ns": added}) + "\n")
                for pair in range(options.pairs):
                    at = options.input + (pair * (options.warm + options.count) if options.walk else 0)
                    held = {}
                    for side in next(turns):
                        extra = added[side.removesuffix("_added")] if side.endswith("_added") else 0
                        if extra and options.clock == "card":
                            rounds, memory = programs[side].turn(options.operation, at + more, options.warm, options.count)
                        else:
                            rounds, memory = programs[side].turn(options.operation, at, options.warm, options.count, extra, marks)
                        held[side] = {"rounds": [lengths(one, note["cores"]) for one in rounds],
                                      "answers": [one["answer"] for one in rounds], "memory": memory}
                    raw.write(json.dumps({"start": start, "pair": pair, "sides": held}) + "\n")
            finally:
                for program in programs.values():
                    program.end()
    print(f"{options.out}: {options.starts} starts of {options.pairs} pairs in {time.monotonic() - began:.0f} s")
    return tell(options.out)


def shown(ns):
    return f"{ns / 1e6:.3f} ms" if ns >= 1e6 else f"{ns / 1e3:.2f} us"


def tell(path):
    lines = [json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines()]
    note, starts, pairs = lines[0], [one for one in lines[1:] if "probes" in one], [one for one in lines[1:] if "pair" in one]
    if not pairs:
        raise Failed(f"{path} holds no pairs")
    sides = list(pairs[0]["sides"])
    place = note["clock"]
    groups = [[one for one in pairs if one["start"] == start["start"]] for start in starts]
    groups = [group for group in groups if group]

    share = note.get("at", 0) / 100

    def turn(pair, side, by=place):
        rounds = pair["sides"][side]["rounds"]
        return math.fsum(one[by] for one in rounds) / len(rounds)

    def high_end(group, side, by):
        return quantile([one[by] for pair in group for one in pair["sides"][side]["rounds"]], share)

    def ratios(over, under, by=place):
        if share:
            figures = [[math.log(high_end(group, over, by) / high_end(group, under, by))] for group in groups]
        else:
            figures = [[math.log(turn(pair, over, by) / turn(pair, under, by)) for pair in group] for group in groups]
        return tuple(map(math.exp, interval(figures)))

    print(f"\n{note['name'] or 'operation ' + str(note['operation'])}, input {note['input']}, by the {note['clock']} clock{f', the {share:.0%} percentile' if share else ''}, "
          f"{len(groups)} starts, {len(pairs)} pairs, turns of {note['count']} rounds ({note['began']})")
    faults = []
    plain_sides = [side for side in sides if note["clock"] != "card" or not side.endswith("_added")]
    different = sum(len({tuple(pair["sides"][side]["answers"]) for side in plain_sides}) > 1 for pair in pairs)
    print(f"  answers: {different} of {len(pairs)} pairs differ")
    if different:
        faults.append("the answers differ")
    rates = [rate for one in starts for rate in one["rates"].values()]
    if max(rates) > min(rates) * (1 + SAME_RATE):
        faults.append(f"the clocks go at rates from {min(rates) / 1e9:.4f} to {max(rates) / 1e9:.4f} GHz")
    past = max((one["thread"] / one["wall"] for pair in pairs for held in pair["sides"].values() for one in held["rounds"] if one["wall"] > 50_000), default=0)
    if past > PAST_THE_WALL:
        faults.append(f"a thread ran {past:.3f} times as long as the time that passed")
    for side in sides:
        every = [one[place] for pair in pairs for one in pair["sides"][side]["rounds"]]
        memory = [pair["sides"][side]["memory"] for pair in pairs]
        mib = {name: median([one[name] for one in memory]) / 1048576 for name in memory[0]}
        card = f", card {mib['card']:.1f}" if mib["card"] else ""
        print(f"  {side:<12} median {shown(median(every)):>12}   95th {shown(quantile(every, 0.95)):>12}   first {shown(pairs[0]['sides'][side]['rounds'][0][place]):>12}"
              f"   MiB: private {mib['private']:.1f}, committed {mib['committed']:.1f}, at most {max(one['peak'] for one in memory) / 1048576:.1f}{card}")
    point, low, high = ratios("control", "rust")
    good = 1 - CONTROL_WITHIN <= low and high <= 1 + CONTROL_WITHIN
    print(f"  control      Rust / Rust  {point:.4f}  [{low:.4f}, {high:.4f}]  {'within' if good else 'NOT within'} {CONTROL_WITHIN:.0%}")
    if not good:
        faults.append("the control is not 1")
    for added, plain in (("rust_added", "rust"), ("blood_added", "blood")):
        if added not in sides:
            continue
        asked = {one["start"]: one["added_ns"][plain] for one in starts}
        figures = [[(turn(pair, added) - turn(pair, plain)) / asked[pair["start"]] for pair in group] for group in groups]
        point, low, high = interval(figures)
        ns = median(list(asked.values()))
        within = ADDED_WITHIN_US * 1000 / ns if ns == ADDED_US * 1000 else SHARE_WITHIN
        good = 1 - within <= low and high <= 1 + within
        print(f"  added {plain:<6} {shown(ns)} asked, {shown(point * ns)} read back  [{shown(low * ns)}, {shown(high * ns)}]  {'found' if good else 'NOT found'}")
        if not good:
            faults.append(f"what was added to {plain} is not read back")
    result = {"name": note["name"], "clock": note["clock"], "faults": faults}
    if note["blood"]:
        point, low, high = ratios("blood", "rust")
        result.update(ratio=point, low=low, high=high)
        print(f"  RESULT       Blood / Rust {point:.4f}  [{low:.4f}, {high:.4f}]  {1 / point:.2f} times as fast; a tenth is {'met' if high <= GOAL else 'not met'}")
        for by in ("thread", "process"):
            if by != place:
                result[by] = ratios("blood", "rust", by)
                print("               {:<12} {:.4f}  [{:.4f}, {:.4f}]".format(by, *result[by]))
        held = {side: [pair["sides"][side]["memory"] for pair in pairs] for side in ("rust", "blood")}
        for name in ("private", "committed", "card"):
            ours, theirs = (median([one[name] for one in held[side]]) for side in ("blood", "rust"))
            if theirs:
                result["memory_" + name] = ours / theirs
        print("  memory       Blood / Rust " + ", ".join(f"{name} {result['memory_' + name]:.2f}" for name in ("private", "committed", "card") if "memory_" + name in result))
    print("  this run counts" if not faults else "  THIS RUN COUNTS FOR NOTHING: " + "; ".join(faults))
    print("json " + json.dumps(result))
    return 3 if faults else 0


def machine_ticks():
    """Idle and whole processor time of the computer."""
    if os.name == "nt":
        parts = [ctypes.c_ulonglong() for _ in range(3)]
        ctypes.WinDLL("kernel32").GetSystemTimes(*map(ctypes.byref, parts))
        idle, kernel, user = (part.value / 1e7 for part in parts)
        return idle, kernel + user
    words = [int(word) for word in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    tick = os.sysconf("SC_CLK_TCK")
    return (words[3] + words[4]) / tick, sum(words) / tick


def chain(options):
    """What must run one after another, and on a free machine the time that passed."""
    print(f"{options.program}\n  operation {options.operation}, input {options.input}, for {options.cores} cores with {options.threads} threads each")
    firsts, found, walls, others = [], [], [], []
    for start in range(options.starts):
        program = Program(options.program, options.cores * options.threads)
        try:
            for at in range(options.pairs):
                asked = options.input + (at * options.count if options.walk else 0)
                rounds, memory = program.turn(options.operation, asked, options.warm, options.count, 0, 1)
                for one in rounds:
                    each = needs(one, options.cores)
                    found.append((sum(each), sum(stage["total"] for stage in one["stages"]), each))
                idle, whole = machine_ticks()
                rounds, memory = program.turn(options.operation, asked, options.warm, options.count)
                idle2, whole2 = machine_ticks()
                walls.extend(one["wall"] for one in rounds)
                firsts.append(rounds[0]["wall"])
                ran = sum(one["process"] for one in rounds) / 1e9
                if whole2 > whole:
                    others.append(max(0.0, 1 - (idle2 - idle + ran) / (whole2 - whole)))
        finally:
            program.end()
    for place in range(len(found[0][2])):
        print(f"  stage {place + 1}: {shown(median([one[2][place] for one in found]))}")
    long = [one[0] for one in found]
    print(f"  one after another: median {shown(median(long))}, 95th {shown(quantile(long, 0.95))}, of {shown(median([one[1] for one in found]))} work in all threads")
    if options.wall:
        print(f"  passed: median {shown(median(walls))}, 95th {shown(quantile(walls, 0.95))}, slowest {shown(max(walls))}, first of a turn {shown(median(firsts))}")
        print(f"  others had at most {max(others, default=0):.1%} of the machine, {median(others or [0]):.1%} at the median; memory at most {memory['peak'] / 1048576:.0f} MiB")
        print(f"  passed / one after another: {median(walls) / median(long):.3f}")
    return 0


def held_by_interval(times, ratio):
    """In how many of `times` made-up runs with this true ratio the interval holds it, with starts and pairs that scatter as ours do:
    1.5 percent from start to start, 3 from pair to pair, and one turn in twenty disturbed, on either side."""
    rng, held = random.Random(7), 0
    for _ in range(times):
        groups = []
        for _ in range(20):
            shift = rng.gauss(0, 0.015)
            groups.append([math.log(ratio) + shift + rng.gauss(0, 0.03) + (rng.choice((-1, 1)) * rng.expovariate(4) if rng.random() < 0.05 else 0) for _ in range(24)])
        _, low, high = interval(groups)
        held += low <= math.log(ratio) <= high
    return held / times


def made_up(ratio, control=1.0, added=1.0, rates=1.0, past=0.5, answer="a"):
    """What `tell` ends with for a run made up of these: Blood against Rust, the control, how much of the added work is read back,
    how far one clock's rate is off, thread against passed time, and Blood's answer."""
    rng = random.Random(3)
    sides = {"rust": 1.0, "blood": ratio, "control": control, "rust_added": 1.1, "blood_added": ratio * (1 + 0.1 * added)}
    lines = [{"operation": 0, "input": 0, "clock": "thread", "at": 0, "name": "made up", "began": "", "count": 4, "blood": True}]
    for start in range(20):
        lines.append({"start": start, "probes": {}, "rates": {side: 4.7e9 * (rates if side == "blood" else 1) for side in sides}, "added_ns": {"rust": 1e5, "blood": ratio * 1e5}})
        for pair in range(12):
            held = {}
            for side, length in sides.items():
                rounds = [dict.fromkeys(("thread", "process", "frame", "chain"), 1e6 * length * rng.gauss(1, 0.01)) for _ in range(4)]
                held[side] = {"rounds": [{**one, "wall": one["thread"] / past, "card": 0.0} for one in rounds], "answers": [answer if side.startswith("blood") else "a"] * 4,
                              "memory": dict.fromkeys(("committed", "private", "whole", "peak"), 1 << 20) | {"card": 0, "card_shared": 0}}
            lines.append({"start": start, "pair": pair, "sides": held})
    with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()) as said:
        path = Path(folder) / "made.jsonl"
        path.write_text("\n".join(map(json.dumps, lines)), encoding="utf-8")
        code = tell(path)
    return code, json.loads(said.getvalue().rsplit("json ", 1)[1])


def prove(options):
    """Every clock and count of the harness against work whose size is known. The bounds leave room for what the programs do
    of their own: Rust's helper threads turn in circles for a while before they sleep, and heaps take memory ahead."""
    faults = []

    def check(what, found, wanted, within):
        good = abs(found - wanted) <= within
        print(f"  {'ok  ' if good else 'FAIL'} {what}: {found:.3f}, expected {wanted:.3f} +- {within:.3f}")
        if not good:
            faults.append(what)

    check("made-up runs whose interval holds the true ratio", held_by_interval(1000, 0.1), 0.95, 0.03)
    check("standard errors to each side with 20 starts", student(20), 2.093, 0.002)
    check("the 95th of a hundred", quantile(range(1, 101), 0.95), 95, 0)
    check("the middle of 1, 2, 3, 4 and 100", middle([100, 1, 3, 2, 4]), 3, 0)
    first = list(itertools.islice(orders(["a", "b", "c", "d", "e"], 1), 240))
    check("how often a side comes first in 240 orders, at least and at most", max(abs(sum(one[place] == side for one in first) - 48) for side in "abcde" for place in range(5)), 0, 0)
    check("orders that are not followed by their reverse", sum(first[at] != first[at + 1][::-1] for at in range(0, 240, 2)), 0, 0)
    code, told = made_up(0.08)
    check("a made-up run of 0.08: the ratio", told["ratio"], 0.08, 0.001)
    check("a made-up run of 0.08: how it ends", code, 0, 0)
    for what, fault in (("a control of 1.05", {"control": 1.05}), ("half of the added work", {"added": 0.5}), ("other answers", {"answer": "b"}),
                        ("a clock that is three hundredths off", {"rates": 1.03}), ("a thread that ran longer than the time", {"past": 1.1})):
        check(f"a made-up run with {what}: how it ends", made_up(0.08, **fault)[0], 3, 0)
    program = Program(options.program, 2 * CORES)

    def least(rounds, clock="thread"):
        return min(one[clock] for one in rounds)

    try:
        nothing, _ = program.probe()
        check("two readings of the clock, us", nothing / 1000, 0.5, 0.5)
        one, _ = program.turn(8, 1, 1, 60)
        unit = least(one)
        print(f"  one unit is {shown(unit)}")
        check("rounds that come back", len(one), 60, 0)
        check("time that passed / time the thread ran, at best", min(each["wall"] / each["thread"] for each in one), 1.0, 0.02)
        two, _ = program.turn(8, 2, 1, 60)
        check("two units / one", least(two) / unit, 2.0, 0.04)
        found = []
        for _ in range(12):
            plain, more = least(program.turn(8, 1, 1, 8)[0]), least(program.turn(8, 1, 1, 8, 200_000)[0])
            found.append((more - plain) / 1000 / program.probe()[1])
        check("200 us added, at the processor's speed of now, us", middle(found), 200.0, 10.0)
        cold, _ = program.turn(8, 4, 0, 20)
        check("the first round of a turn that begins cold, units", cold[0]["thread"] / unit, 5.0, 1.0)
        warm, _ = program.turn(8, 4, 1, 20)
        check("the dearest round when one warms up, units", max(each["thread"] for each in warm) / unit, 1.0, 1.0)
        side, _ = program.turn(8, 3, 1, 60, 0, 1)
        check("stages between the marks", len(side[0]["stages"]), 3, 0)
        check("all threads, units", min(sum(stage["total"] for stage in each["stages"]) for each in side) / unit, 5.0, 1.0)
        check("one unit, two side by side, 3 ms of a timer: ms", min(sum(needs(each, CORES)) for each in side) / 1e6, 3 * unit / 1e6 + 3, 0.2 * unit / 1e6)
        longer, _ = program.turn(8, 3, 1, 60, 1_000_000, 1)
        check("1 ms added to a chain, ms", (min(sum(needs(each, CORES)) for each in longer) - min(sum(needs(each, CORES)) for each in side)) / 1e6, 1.0, 0.1)
        plain, _ = program.turn(8, 3, 1, 60)
        check("the own thread beside a helper and a timer, units", least(plain) / unit, 3.0, 2.1)
        check("all threads without marks, units", least(plain, "process") / unit, 5.0, 1.0)
        short, _ = program.turn(8, 6, 1, 60, 0, 1)
        check("one unit, then threads of one, two and three that end: units", min(sum(needs(each, CORES)) for each in short) / unit, 4.0, 0.7)
        _, before = program.turn(8, 1, 0, 1)
        _, after = program.turn(8, 5, 0, 1)
        check("64 MiB kept: private, MiB", (after["private"] - before["private"]) / 1048576, 64, 3)
        check("64 MiB kept: committed, MiB", (after["committed"] - before["committed"]) / 1048576, 64, 5)
        if options.card:
            ratios = []
            for at in range(30):
                pair = {layers: program.turn(4, layers, 3, 5) for layers in ((300, 600) if at % 2 else (600, 300))}
                held = pair[600][1]
                ratios.append(math.fsum(one["card"] for one in pair[600][0]) / math.fsum(one["card"] for one in pair[300][0]))
            check("600 layers / 300 by the card's clock", middle(ratios), 2.0, 0.1)
            long, _ = program.turn(4, 2000, 3, 20)
            check("the card's time / the time that passed, at best", max(one["card"] / one["wall"] for one in long), 0.9, 0.12)
            _, kept = program.turn(9, 256, 0, 1)
            check("256 MiB kept on the card, MiB", (kept["card"] - held["card"]) / 1048576, 256, 8)
    finally:
        program.end()
    print("  the harness counts right" if not faults else f"  THE HARNESS IS WRONG in {len(faults)}: " + "; ".join(faults))
    return 3 if faults else 0


def operations():
    baseline = tomllib.loads((HERE / "desktop-baseline.toml").read_text(encoding="utf-8"))
    ours = tomllib.loads((HERE / "operations.toml").read_text(encoding="utf-8"))
    names, told = [one["name"] for one in baseline["operation"]], [one["name"] for one in ours["operation"]]
    faults = [f"{name} is told {told.count(name)} times" for name in names if told.count(name) != 1] + [f"{name} is no operation" for name in told if name not in names]
    groups, scenes = ours["group"], {one["name"] for one in baseline["memory"]}
    for one in ours["operation"]:
        if one["group"] not in groups:
            faults.append(f"{one['name']}: there is no group {one['group']}")
            continue
        faults += [f"{one['name']}: the baseline has no memory called {name}" for name in one.get("memory", groups[one["group"]]["memory"]) if name not in scenes]
    if faults:
        raise Failed("\n".join(faults))
    held = {one["name"]: one for one in baseline["operation"]}
    return [{**groups[one["group"]], **one, "baseline_ms": held[one["name"]]["baseline_ms"], "spread_ms": held[one["name"]]["spread_ms"]} for one in ours["operation"]], ours


def table(options):
    rows, ours = operations()
    if options.check:
        print(f"{len(rows)} operations, all of the baseline, each once")
        return 0
    if options.json:
        print(json.dumps(rows, indent=1))
        return 0
    for one in rows:
        goal = one.get("goal_ms", one["baseline_ms"] / 10)
        print(f"\n{one['name']}\n  Rust {one['baseline_ms']} ms (+-{one['spread_ms']}), goal {goal:.4g} ms{' at the 95th' if one.get('goal_at') else ''}; judged by {one['judged']}")
        for key in ("times", "fault", "beside", "needs", "now", "provides"):
            if one.get(key):
                print(f"  {key}: {', '.join(one[key]) if isinstance(one[key], list) else one[key]}")
        print(f"  memory: {', '.join(one['memory'])} and of the card")
    print("\nwhat an app has to provide, once for all rows:")
    for name, one in ours["provides"].items():
        print(f"  {name} ({one['unit']}): {one['what']}\n    in Rust: {one['rust']}")
    print(f"\n{len(rows)} operations; {sum(one['blood_now'] for one in rows)} can be measured whole in Blood now, {sum(bool(one.get('now')) for one in rows)} in part")
    return 0


def main():
    parser = argparse.ArgumentParser(prog="python perf/pace.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    kinds = parser.add_subparsers(dest="kind", required=True)
    one = kinds.add_parser("run")
    one.add_argument("--rust", required=True)
    one.add_argument("--blood")
    one.add_argument("--clock", choices=JUDGED, default="thread")
    one.add_argument("--name", default="")
    one.add_argument("--out", required=True)
    one.add_argument("--no-added", action="store_true")
    one.add_argument("--added-share", action="store_true", help="add a share of the operation, not 10 us, however short it is")
    one.add_argument("--seed", type=int, default=1)
    two = kinds.add_parser("chain")
    two.add_argument("--program", required=True)
    two.add_argument("--wall", action="store_true")
    for each, starts, pairs, cores in ((one, 20, 24, 0), (two, 3, 10, 4)):
        each.add_argument("--operation", type=int, required=True)
        each.add_argument("--input", type=int, default=0)
        each.add_argument("--starts", type=int, default=starts)
        each.add_argument("--pairs", type=int, default=pairs)
        each.add_argument("--warm", type=int, default=1)
        each.add_argument("--count", type=int, default=5)
        each.add_argument("--cores", type=int, default=cores)
        each.add_argument("--walk", action="store_true", help="each pair goes on with the next inputs")
        each.add_argument("--threads", type=int, default=2, help="of a core; a Boat machine has one")
    one.add_argument("--at", type=int, default=0, help="judge by this percentile instead of the mean")
    five = kinds.add_parser("prove")
    five.add_argument("--program", required=True)
    five.add_argument("--card", action="store_true")
    three = kinds.add_parser("tell")
    three.add_argument("raw", nargs="+")
    four = kinds.add_parser("table")
    four.add_argument("--json", action="store_true")
    four.add_argument("--check", action="store_true")
    options = parser.parse_args()
    try:
        if options.kind == "tell":
            return max(tell(path) for path in options.raw)
        return {"run": run, "chain": chain, "prove": prove, "table": table}[options.kind](options)
    except Failed as failed:
        print(failed, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
