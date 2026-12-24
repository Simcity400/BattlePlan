"""Times the Rust app and the Blood app against each other on a computer that is never quiet (Python 3.11+).

    python perf/pace.py run --row NAME --rust COMMAND --blood COMMAND [options] --out RAW.jsonl
    python perf/pace.py run --rust COMMAND --blood COMMAND --operation N [--input N] [options] --out RAW.jsonl
    python perf/pace.py chain --program COMMAND [--row NAME] [--operation N] [--input N] [--cores 4] [--wall] [--out RAW.jsonl]
    python perf/pace.py judge RAW.jsonl ..
    python perf/pace.py tell RAW.jsonl ..
    python perf/pace.py prove [--program COMMAND [--card]]
    python perf/pace.py table [--json] [--check]

A COMMAND starts a program that holds blood/pkg/pace/native/pace.c and answers its turns; what follows the program's name is
handed on. On Linux a program that ends in .exe is started with Wine.

`run` starts three programs at once and lets one of them work at a time: Rust, Blood, and Rust again (the control). All do the
same rounds on the same input, one after the other, each once as it is and once with a little work added inside the clock,
and the order of these six turns changes from pair to pair so that each stands in each place equally often. Fresh programs are
started twenty times, because where a program lies in memory changes its speed for as long as it runs. A pair is one turn of
each; a turn counts as the mean of its rounds. Judged is one of these clocks, none of which goes on while others have the processor:
    chain    what must run one after another on four cores, and the card. All rows of the speed gate are judged by it
    thread   the cycles that the thread itself ran, for a piece of the app that works on one thread. What helpers did beside
             it is printed as missing
    process  the cycles of all threads of the program
    card     the time by the card's own clock
What the neighbours still do to caches and to the processor's speed hits both sides alike.

The chain counts the threads at the marks that the program sets where one stage ends and the next begins, and adds up what a
computer with free cores would need: of each stage the busiest thread, or all threads divided by the cores, or the time that
the program itself asked a timer for, whichever is most; then the time that the card took by its own clock. A turn of the app
that works on one thread and ends its clock at the last send is a chain of one stage and needs no marks. A mark costs about a
microsecond. Waking threads and uneven work come on top of it on a free computer. Where a stage keeps both threads of every
core busy it can also be longer than the time that passes, by a quarter where it was tried, because both count their cycles:
that can cost a program a pass and never give it one.

Each start gives one figure: the mean of the ratios of its pairs (of their logarithms) without the lowest and the highest fifth.
The result is the mean over the starts, and its 95 percent interval is Student's over the starts, because pairs of the same
programs are not independent of each other. This rule was chosen on runs of a program against itself, before Rust and Blood
were paired for the first time. With `--at 95` each start gives the 95th percentile of all its rounds instead. A run counts
only if
    the answers of all were equal in every round. Of an operation that may show another hour than the one asked for, only
    rounds with the exact picture have to be, and Blood has to be exact in all of them. If Rust was not, it does the same turns
    once more behind each start's pairs, with as much time as it wants, and its exact pictures are what all others are held
    against. Its share of exact rounds is printed,
    there were answers at all, and with `--walk` not the same one to every input,
    the control is the Rust program, and its whole interval lies within 3 percent of 1,
    the added work is read back: 10 us within 2 us on both sides, or for a long operation a tenth of it within a fifth, on the
    card a tenth more layers,
    the clocks of all three go at the same rate within half a percent (all are converted by the middle one), and no thread ran longer
    than the time that passed.
Otherwise it says so and ends with 3. A row with a goal in milliseconds is judged by Blood's length alone: there the control and
what was added to Rust are only told.

With `--row` the run is held against that row of operations.toml: on four cores with two threads each, by the chain, at the
row's percentile, a cold row without a round to warm up. It ends with 4 when the row does not hold in it, that is unless
    the upper end of Blood against Rust is at most a tenth, and the upper end of Blood's own length at most a tenth of the
    committed baseline. A row with a goal of the user's own (goal_ms) has that in place of both. Where the baseline timed a map
    that stood still, only the comparison with Rust counts. Neither the first round of a start nor its slowest is worse than Rust's,
    Blood holds no more memory than Rust in the same turns, nor than the baseline: of its own and committed, now and at most,
    and of the card. The baseline's own 5 percent are allowed,
    Blood's other threads do no more than Rust's outside the clock, between the rounds and in the 50 ms behind each turn,
    no wait stayed untold: the round that passed quickest took about as long as its chain. On a full computer that can fail
    without a fault, so it is left open for `chain` on a free machine.
Without `--row` nothing is called met.

`judge` puts the runs of a row together. An interval says how sure a figure is for the hour it was taken in: the same two
programs came out 7 percent apart within minutes, because other work beside them presses on the caches in another way. So it
takes three runs at different times, and the worst of them counts. One of them has to be made with `--empty-cache`, which fills
the processor's cache with something else before every round, so that nothing passes because this computer has a large one. A
figure also belongs to one program and not to its source: a change elsewhere in the program made untouched Blood code 1.46
times as fast, most likely because the compiler decides by the whole program what it optimizes together. So the runs have to be
of the same two programs, and the rows are judged on the finished app.

`chain` prints the chain of one program and with `--wall` the time that passed beside it, for a machine that does nothing else
(perf/alone.py). A goal in milliseconds needs that as well: there the time that passed has to stay below it too, for the part
without a card, and every picture has to be the exact one. Whether the machine is free is looked at while the program waits.

`prove` tries the judging on made-up runs, and with a program its clocks, the marks, the rounds that only warm up, the memory
and the work outside the clock on work whose size is known. The harness in the program does that work itself, so every program
that holds it can be tried. `--floors` prints beside a run what an empty send and one triangle over the whole picture take.

Pairs and `prove` belong on Windows itself, where a thread's clock counts cycles. Under Wine 9 it counts the nanoseconds that the
thread ran, and a machine whose speed changes makes them wander by several percent. The runs notice it and count for nothing.
Wine 12 lets no program ask Linux for its clocks: there answers can be compared and nothing timed.

`table` prints the 59 operations of perf/desktop-baseline.toml with what perf/operations.toml says of each.
"""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import time

from pace_judge import ADDED_US, CLOCKS, CORES, Failed, Run, goal_ms, judge, median, operations, quantile, row_named, shown, tell
from pace_program import Program, lengths, orders, started_with
from pace_prove import prove

ADDED_SHARE = 0.1
REST_S = 1.0
LONG_US = 500.0


def identity(command):
    """What a program is known by: a run belongs to one program and not to its source."""
    words = started_with(command)
    file = shutil.which(words[words[0] == "wine"]) or words[words[0] == "wine"]
    return hashlib.sha256(Path(file).read_bytes()).hexdigest()[:16]


def now():
    return time.strftime("%Y-%m-%d %H:%M:%S")


def for_the_row(options):
    """What a row settles by itself."""
    if options.row:
        row = row_named(options.row)
        options.operation = row["number"] if options.operation is None else options.operation
        options.name, options.clock, options.at, options.cores = options.row, "chain", row.get("at", 0), options.cores or CORES
        options.warm = row.get("warm", options.warm)
    if options.operation is None:
        raise Failed("--operation or --row is missing")


def card_floors(program):
    """The least time that passed for each send that `operations.toml` calls a floor."""
    return {name: min(one["wall"] for one in program.turn(common["operation"], 1, 1, 10)[0]) for name, common in operations()[1]["common"].items() if common.get("floor")}


def run(options, begin):
    for_the_row(options)
    commands = {"rust": options.rust, "blood": options.blood or options.rust, "control": options.rust}
    turns = orders([*commands] if options.no_added else [*commands, *(side + "_added" for side in commands)], options.seed)
    began, cores = time.monotonic(), options.cores or CORES
    more, how = round(options.input * ADDED_SHARE), {"marks": int(options.clock == "chain"), "empty": options.empty_cache, "after": options.after}

    def turn(program, at, extra=0.0):
        rounds, memory = program.turn(options.operation, at, options.warm, options.count, extra, **how)
        return {"rounds": [lengths(one, cores) for one in rounds], "answers": [one["answer"] for one in rounds], "memory": memory}

    with open(options.out, "w", encoding="utf-8") as raw:
        def write(line):
            raw.write(json.dumps(line) + "\n")

        write({"kind": "pairs", "operation": options.operation, "input": options.input, "clock": options.clock, "at": options.at, "name": options.name, "row": options.row, "began": now(),
               "processors": os.cpu_count(), "cores": options.cores, "warm": options.warm, "count": options.count, "walk": options.walk, "emptied": options.empty_cache, "after": options.after,
               "blood": options.blood is not None, "commands": commands, "programs": {side: identity(command) for side, command in commands.items()}})
        for start in range(options.starts):
            programs = {}
            try:
                for side in commands:
                    programs[side] = begin(commands[side], options.cores * options.threads)
                for program in programs.values():
                    program.ready()
                rates = {side: programs[side].hz["thread"] for side in programs}
                for program in programs.values():
                    program.hz["thread"] = median(list(rates.values()))
                line = {"start": start, "rates": rates, "probes": {side: programs[side].probe() for side in programs}}
                empty = {side: programs[side].turn(0, 0, 1, 40, what="known", marks=how["marks"])[0] for side in ("rust", "blood")}
                line["floor"] = {side: median([lengths(one, cores).get(options.clock, 0) for one in empty[side]]) for side in empty}
                if options.floors:
                    line["card_floors"] = {side: card_floors(programs[side]) for side in ("rust", "blood")}
                first = {side: turn(programs[side], options.input) for side in programs}
                line["added_ns"] = {}
                for side in ("rust", "blood"):
                    length = median([one[options.clock] for one in first[side]["rounds"]])
                    line["added_ns"][side] = ADDED_SHARE * length if options.added_share or length > LONG_US * 1000 else ADDED_US * 1000
                    if options.clock == "card":
                        line["added_ns"][side] = more / options.input * length if options.input else 0
                line["added_ns"]["control"] = line["added_ns"]["rust"]
                write(line)
                late = set()
                for pair in range(options.pairs):
                    at, held = options.input + (pair * (options.warm + options.count) if options.walk else 0), {}
                    for side in next(turns):
                        plain = side.removesuffix("_added")
                        extra = line["added_ns"][plain] if side != plain else 0
                        held[side] = turn(programs[plain], at + more) if extra and options.clock == "card" else turn(programs[plain], at, extra)
                    if any(one["behind"] for one in held["rust"]["rounds"]):
                        late.add(at)
                    write({"start": start, "pair": pair, "at": at, "sides": held})
                for at in sorted(late):
                    rounds, _ = programs["control"].turn(options.operation, at, options.warm, options.count, settled=True)
                    if any(one["behind"] for one in rounds):
                        raise Failed("Rust shows another hour even when it may take as long as it wants")
                    write({"start": start, "at": at, "exact": [one["answer"] for one in rounds]})
            finally:
                for program in programs.values():
                    program.end()
        write({"ended": now()})
    print(f"{options.out}: {options.starts} starts of {options.pairs} pairs in {time.monotonic() - began:.0f} s")
    return tell(Run.read(options.out))["code"]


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


def chain(options, begin):
    """What must run one after another, and on a free machine the time that passed."""
    for_the_row(options)
    print(f"{options.program}\n  operation {options.operation}, input {options.input}, for {options.cores} cores with {options.threads} threads each")
    found, passed, firsts, others, peaks, resting = [], [], [], [], [], []

    def busy_for(seconds):
        idle, whole = machine_ticks()
        time.sleep(seconds)
        idle2, whole2 = machine_ticks()
        return 1 - (idle2 - idle) / max(whole2 - whole, 1e-9)

    for _ in range(options.starts):
        program = begin(options.program, options.cores * options.threads).ready()
        resting.append(busy_for(REST_S))
        try:
            for at in range(options.pairs):
                asked = options.input + (at * options.count if options.walk else 0)
                found.extend(lengths(one, options.cores) for one in program.turn(options.operation, asked, options.warm, options.count, marks=1, empty=options.empty_cache)[0])
                idle, whole = machine_ticks()
                rounds, memory = program.turn(options.operation, asked, options.warm, options.count, empty=options.empty_cache)
                idle2, whole2 = machine_ticks()
                passed.extend({"wall": one["wall"], "behind": one["behind"]} for one in rounds)
                firsts.append(rounds[0]["wall"])
                peaks.append(memory["peak_committed"])
                ran = sum(one["process"] for one in rounds) / 1e9
                if whole2 > whole:
                    others.append(max(0.0, 1 - (idle2 - idle + ran) / (whole2 - whole)))
        finally:
            program.end()
    for place in range(max(len(one["stages"]) for one in found)):
        there = [one["stages"][place] for one in found if len(one["stages"]) > place]
        print(f"  stage {place + 1}: {shown(1000 * median([needed for _, needed, _ in there]))}, {shown(1000 * min(passed for passed, _, _ in there))} passed at least"
              + (f", in {len(there)} of {len(found)} rounds" if len(there) < len(found) else ""))
    long, cards = [one["chain"] for one in found], [one["card"] for one in found]
    print(f"  one after another{', the card with it' if any(cards) else ''}: median {shown(median(long))}, 95th {shown(quantile(long, 0.95))}, "
          f"of {shown(median([1000 * sum(total for _, _, total in one['stages']) for one in found]))} work in all threads" + (f" and {shown(median(cards))} of the card" if any(cards) else ""))
    late = sum(bool(one["behind"]) for one in (*found, *passed))
    if late:
        print(f"  NOT THE EXACT PICTURE in {late} of {len(found) + len(passed)} rounds")
    walls = [one["wall"] for one in passed]
    if options.wall:
        print(f"  passed: median {shown(median(walls))}, 95th {shown(quantile(walls, 0.95))}, slowest {shown(max(walls))}, first of a turn {shown(median(firsts))}")
        print(f"  the machine was busy for {median(resting):.1%} of the time while the program waited. While it worked others, Wine among them, had {median(others or [0]):.1%} at the median; memory at most {max(peaks) / 1048576:.0f} MiB")
        print(f"  passed / one after another: {median(walls) / median(long):.3f}")
    if options.out:
        note = {"kind": "free", "row": options.row, "program": identity(options.program), "cores": options.cores, "resting": resting, "began": now()}
        Path(options.out).write_text("".join(json.dumps(line) + "\n" for line in (note, *found, *passed)), encoding="utf-8")
    return 0


def table(options, _):
    rows, ours = operations()
    if options.check:
        print(f"{len(rows)} operations, all of the baseline, each once")
        return 0
    if options.json:
        print(json.dumps(rows, indent=1))
        return 0
    for one in rows:
        goal = goal_ms(one)
        goal = f"goal {goal:.4g} ms" if goal else "goal a tenth of what Rust takes in the same run"
        print(f"\n{one['number']} {one['name']}\n  Rust {one['baseline_ms']} ms (+-{one['spread_ms']}), {goal}{' at the 95th percentile' if one.get('at') == 95 else ''}")
        for key in ("times", "fault", "beside", "needs", "now", "provides"):
            if one.get(key):
                print(f"  {key}: {', '.join(one[key]) if isinstance(one[key], list) else one[key]}")
        print(f"  memory: at most {', '.join(f'{name} {mib}' for name, mib in one['memory_mib'].items())}, and no more than Rust, on the card too")
    print("\nwhat an app has to provide, once for all rows:")
    for name, one in ours["provides"].items():
        print(f"  {name} ({one['unit']}): {one['what']}\n    in Rust: {one['rust']}")
    print("\noperations that every program answers:")
    for name, one in ours["common"].items():
        print(f"  {one['operation']} {name}: {one['what']}")
    print(f"\n{len(rows)} operations; {sum(one['blood_now'] for one in rows)} can be measured whole in Blood now, {sum(bool(one.get('now')) for one in rows)} in part")
    return 0


def main(words=None, begin=Program):
    """`begin` starts a program; the self-test has one that starts nothing."""
    parser = argparse.ArgumentParser(prog="python perf/pace.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    kinds = parser.add_subparsers(dest="kind", required=True)
    one = kinds.add_parser("run")
    one.add_argument("--rust", required=True)
    one.add_argument("--blood")
    one.add_argument("--clock", choices=CLOCKS, default="thread")
    one.add_argument("--name", default="")
    one.add_argument("--out", required=True)
    one.add_argument("--no-added", action="store_true")
    one.add_argument("--added-share", action="store_true", help="add a share of the operation, not 10 us, however short it is")
    one.add_argument("--floors", action="store_true", help="time an empty send and one triangle on the card as well")
    one.add_argument("--after", type=int, default=50, help="milliseconds behind each turn in which the work of other threads is still counted")
    one.add_argument("--seed", type=int, default=1)
    one.add_argument("--at", type=int, default=0, help="judge by this percentile instead of the mean")
    two = kinds.add_parser("chain")
    two.add_argument("--program", required=True)
    two.add_argument("--wall", action="store_true")
    two.add_argument("--out", help="for judge")
    for each, starts, pairs, cores in ((one, 20, 24, 0), (two, 3, 10, CORES)):
        each.add_argument("--row", help="hold the run against this row of operations.toml")
        each.add_argument("--operation", type=int, help="the row's number if left out")
        each.add_argument("--input", type=int, default=0)
        each.add_argument("--starts", type=int, default=starts)
        each.add_argument("--pairs", type=int, default=pairs)
        each.add_argument("--warm", type=int, default=1)
        each.add_argument("--count", type=int, default=5)
        each.add_argument("--cores", type=int, default=cores)
        each.add_argument("--walk", action="store_true", help="each pair goes on with the next inputs")
        each.add_argument("--threads", type=int, default=2, help="of a core; a Boat machine has one")
        each.add_argument("--empty-cache", action="store_true", help="fill the processor's cache with something else before every round")
    three = kinds.add_parser("prove")
    three.add_argument("--program")
    three.add_argument("--card", action="store_true")
    for name in ("tell", "judge"):
        kinds.add_parser(name).add_argument("raw", nargs="+")
    four = kinds.add_parser("table")
    four.add_argument("--json", action="store_true")
    four.add_argument("--check", action="store_true")
    options = parser.parse_args(words)
    try:
        match options.kind:
            case "tell":
                return max(tell(Run.read(path))["code"] for path in options.raw)
            case "judge":
                return judge([[json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines()] for path in options.raw])
            case "prove":
                return prove(options.program, options.card)
        return {"run": run, "chain": chain, "table": table}[options.kind](options, begin)
    except Failed as failed:
        print(failed, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
