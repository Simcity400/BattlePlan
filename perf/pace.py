"""Times the Rust app and the Blood app against each other on a computer that is never quiet (Python 3.11+).

    python perf/pace.py run --rust COMMAND --blood COMMAND --operation N [--input N] [options] --out RAW.jsonl
    python perf/pace.py tell RAW.jsonl ..
    python perf/pace.py chain --program COMMAND --operation N [--input N] [--cores 4] [--wall]
    python perf/pace.py table [--json] [--check]

A COMMAND starts a program that holds blood/pkg/pace/native/pace.c and answers its turns; what follows the program's name is
handed on. On Linux a program that ends in .exe is started with Wine.

`run` starts five programs at once and lets one of them work at a time: Rust, Blood, Rust again (the control), and Rust and
Blood with a little work added inside the clock. All do the same rounds on the same input, one after the other, and the
order changes from pair to pair so that each stands in each place equally often. Fresh programs are started several times,
because where a program lies in memory changes its speed for as long as it runs. A pair is one turn of each; a turn counts
as the median of its rounds. Judged are the cycles that the thread itself ran (`thread`), those of all threads of the program
(`process`), or the time by the card's own clock (`card`). None of them grows while others have the processor or the card's
clock is not ours to read, and what the neighbours still do to caches and clocks hits both sides alike.

The figure is the median of the ratios of the pairs. Its 95 percent interval comes from drawing programs, then pairs within
them, again and again. A run counts only if
    the answers of all five were equal in every round,
    the control's whole interval lies within 3 percent of 1,
    the added work is read back: 10 us within 2 us on both sides, or for a long operation the added share within a fifth.
Otherwise it says so and ends with 3. The goal is met when the upper end of Blood against Rust is at most a tenth.

`chain` is for the goals in milliseconds. It counts the threads at the marks that the program sets where one stage ends and the
next begins, and adds up what a computer with free cores would need: of each stage the busiest thread, or all threads
divided by the cores, or the time that the program itself asked a timer for, whichever is most. With `--wall`, on a machine that does nothing else, it prints beside it the time that
really passed.

`table` prints the 59 operations of perf/desktop-baseline.toml with what perf/operations.toml says of each.
"""
import argparse
import ctypes
import itertools
import json
import math
import os
from pathlib import Path
import random
import shlex
import subprocess
import sys
import time
import tomllib

HERE = Path(__file__).resolve().parent
CLOCKS = ("thread", "wall", "process")
CONTROL_WITHIN = 0.03
ADDED_US, ADDED_WITHIN_US = 10.0, 2.0
ADDED_SHARE, SHARE_WITHIN = 0.05, 0.2
GOAL = 0.1
DRAWS = 2000


class Failed(Exception):
    pass


def mask_of(cores):
    return (1 << 2 * cores) - 1


def limit(process, cores):
    """Keeps a program that was just started on the first cores, two threads each."""
    if os.name == "nt":
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        if not kernel.SetProcessAffinityMask(int(process._handle), mask_of(cores)):
            raise ctypes.WinError(ctypes.get_last_error())
    else:
        os.sched_setaffinity(process.pid, {at for at in range(2 * cores) if at < (os.cpu_count() or 1)})


class Program:
    """A running program that answers turns."""

    def __init__(self, command, cores=0):
        words = shlex.split(command) if isinstance(command, str) else list(command)
        if os.name != "nt" and words[0].lower().endswith(".exe"):
            words = ["wine", *words]
        env = dict(os.environ)
        if cores:
            env["BLOOD_THREADS"] = env["RAYON_NUM_THREADS"] = str(2 * cores)
        self.name = " ".join(words)
        self.process = subprocess.Popen(words, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env)
        if cores:
            limit(self.process, cores)
        words = self.line().split()
        if words[:2] != ["pace", "1"]:
            raise Failed(f"{self.name} does not answer turns: {' '.join(words)}")
        self.hz = {"thread": float(words[2]), "wall": float(words[3]), "process": float(words[2])}
        self.processors = int(words[5])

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
                return rounds, dict(zip(names, map(int, words[1:]), strict=True))
            else:
                raise Failed(f"{self.name} said {' '.join(words)}")

    def stage(self, word):
        wall, own, busiest, total, timer = map(int, word.split(":"))
        thread = self.hz["thread"]
        return {"wall": wall / self.hz["wall"] * 1e9, "own": own / thread * 1e9, "busiest": busiest / thread * 1e9, "total": total / thread * 1e9, "timer": float(timer)}

    def probe(self):
        """Two readings of the clock, and a fixed piece of work, in nanoseconds."""
        self.say("probe")
        _, nothing, fixed = self.line().split()
        return int(nothing) / self.hz["thread"] * 1e9, int(fixed) / self.hz["thread"] * 1e9

    def end(self):
        try:
            self.say("end")
            self.process.wait(30)
        except (Failed, subprocess.TimeoutExpired):
            self.process.kill()
            self.process.wait()


def median(values):
    ordered = sorted(values)
    middle = len(ordered) // 2
    return ordered[middle] if len(ordered) % 2 else (ordered[middle - 1] + ordered[middle]) / 2


def quantile(values, share):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(share * len(ordered)) - 1)]


def interval(groups, figure, seed=1):
    """`figure` of all values, and the 95 percent interval from drawing groups, then values within them."""
    rng = random.Random(seed)
    drawn = []
    for _ in range(DRAWS):
        values = []
        for group in rng.choices(groups, k=len(groups)):
            values.extend(rng.choices(group, k=len(group)))
        drawn.append(figure(values))
    drawn.sort()
    return figure(list(itertools.chain.from_iterable(groups))), drawn[int(0.025 * DRAWS)], drawn[int(0.975 * DRAWS) - 1]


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
    with open(options.out, "w", encoding="utf-8") as raw:
        note = {"operation": options.operation, "input": options.input, "clock": options.clock, "name": options.name, "began": time.strftime("%Y-%m-%d %H:%M"),
                "processors": os.cpu_count(), "cores": options.cores, "warm": options.warm, "count": options.count, "blood": options.blood is not None}
        raw.write(json.dumps(note) + "\n")
        for start in range(options.starts):
            programs = {}
            try:
                for side in next(turns):
                    programs[side] = Program(commands[side], options.cores)
                probes = {side: programs[side].probe() for side in programs}
                added = ADDED_US * 1000
                if not options.no_added:
                    rounds, _ = programs["rust"].turn(options.operation, options.input, options.warm, options.count)
                    length = median([one["thread"] for one in rounds])
                    if length > ADDED_US * 1000 / ADDED_SHARE * 5 or options.added_share:
                        added = ADDED_SHARE * length
                raw.write(json.dumps({"start": start, "probes": probes, "added_ns": added}) + "\n")
                for pair in range(options.pairs):
                    at = options.input + (pair * (options.warm + options.count) if options.walk else 0)
                    held = {}
                    for side in next(turns):
                        extra = added if side.endswith("_added") else 0
                        rounds, memory = programs[side].turn(options.operation, at, options.warm, options.count, extra)
                        held[side] = {"rounds": [[round(one[clock], 1) for clock in CLOCKS] + [one["card"]] for one in rounds],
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
    place = (*CLOCKS, "card").index(note["clock"])
    groups = [[one for one in pairs if one["start"] == start["start"]] for start in starts]
    groups = [group for group in groups if group]

    def turn(pair, side):
        return median([one[place] for one in pair["sides"][side]["rounds"]])

    def ratios(over, under):
        point, low, high = interval([[math.log(turn(pair, over) / turn(pair, under)) for pair in group] for group in groups], median)
        return math.exp(point), math.exp(low), math.exp(high)

    print(f"\n{note['name'] or 'operation ' + str(note['operation'])}, input {note['input']}, by the {note['clock']} clock, "
          f"{len(groups)} starts, {len(pairs)} pairs, turns of {note['count']} rounds ({note['began']})")
    faults = []
    different = sum(len({tuple(held["answers"]) for held in pair["sides"].values()}) > 1 for pair in pairs)
    print(f"  answers: {different} of {len(pairs)} pairs differ")
    if different:
        faults.append("the answers differ")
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
        asked = {one["start"]: one["added_ns"] for one in starts}
        figures = [[(turn(pair, added) - turn(pair, plain)) / asked[pair["start"]] for pair in group] for group in groups]
        point, low, high = interval(figures, median)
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
    print(f"{options.program}\n  operation {options.operation}, input {options.input}, for {options.cores} cores")
    firsts, found, walls, others = [], [], [], []
    for start in range(options.starts):
        program = Program(options.program, options.cores)
        try:
            for at in range(options.pairs):
                rounds, memory = program.turn(options.operation, options.input + at * options.count, options.warm, options.count, 0, 1)
                for one in rounds:
                    needs = [max(stage["busiest"], stage["total"] / options.cores, stage["timer"]) for stage in one["stages"]]
                    found.append((sum(needs), sum(stage["total"] for stage in one["stages"]), needs))
                idle, whole = machine_ticks()
                rounds, memory = program.turn(options.operation, options.input + at * options.count, options.warm, options.count)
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
    needs = [one[0] for one in found]
    print(f"  one after another: median {shown(median(needs))}, 95th {shown(quantile(needs, 0.95))}, of {shown(median([one[1] for one in found]))} work in all threads")
    if options.wall:
        print(f"  passed: median {shown(median(walls))}, 95th {shown(quantile(walls, 0.95))}, slowest {shown(max(walls))}, first of a turn {shown(median(firsts))}")
        print(f"  others had at most {max(others, default=0):.1%} of the machine, {median(others or [0]):.1%} at the median; memory at most {memory['peak'] / 1048576:.0f} MiB")
        print(f"  passed / one after another: {median(walls) / median(needs):.3f}")
    return 0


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
        print(f"\n{one['name']}\n  Rust {one['baseline_ms']} ms (+-{one['spread_ms']}), goal {goal:.4g} ms{' at the 95th' if one.get('goal_ms') else ''}; judged by {one['judged']}")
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
    one.add_argument("--clock", choices=(*CLOCKS, "card"), default="thread")
    one.add_argument("--name", default="")
    one.add_argument("--out", required=True)
    one.add_argument("--walk", action="store_true", help="each pair goes on with the next inputs")
    one.add_argument("--no-added", action="store_true")
    one.add_argument("--added-share", action="store_true", help="add a share of the operation, not 10 us, however short it is")
    one.add_argument("--seed", type=int, default=1)
    two = kinds.add_parser("chain")
    two.add_argument("--program", required=True)
    two.add_argument("--wall", action="store_true")
    for each, starts, pairs, cores in ((one, 5, 60, 0), (two, 3, 10, 4)):
        each.add_argument("--operation", type=int, required=True)
        each.add_argument("--input", type=int, default=0)
        each.add_argument("--starts", type=int, default=starts)
        each.add_argument("--pairs", type=int, default=pairs)
        each.add_argument("--warm", type=int, default=1)
        each.add_argument("--count", type=int, default=5)
        each.add_argument("--cores", type=int, default=cores)
    three = kinds.add_parser("tell")
    three.add_argument("raw", nargs="+")
    four = kinds.add_parser("table")
    four.add_argument("--json", action="store_true")
    four.add_argument("--check", action="store_true")
    options = parser.parse_args()
    try:
        if options.kind == "tell":
            return max(tell(path) for path in options.raw)
        return {"run": run, "chain": chain, "table": table}[options.kind](options)
    except Failed as failed:
        print(failed, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
