"""Times the Rust app and the Blood app against each other on a computer that is never quiet (Python 3.11+).

    python perf/pace.py run --row NAME --rust COMMAND --blood COMMAND [options] --out RAW.jsonl
    python perf/pace.py run --rust COMMAND --blood COMMAND --operation N [--input N] [--inputs N] [options] --out RAW.jsonl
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
each. With `--proof-every 4` what only proves the method, the control and the work added to Rust, is done in one pair of four. A turn
counts as the mean of its rounds. The very first turn of each program, with nothing warmed up before it, is kept
and judged by itself. Judged is one of these clocks, none of which goes on while others have the processor:
    chain    what must run one after another on four cores, and the card. All rows of the speed gate are judged by it
    thread   the cycles that the thread itself ran, for a piece of the app that works on one thread. What helpers did beside
             it is printed as missing
    process  the cycles of all threads of the program
    card     the time by the card's own clock
What the neighbours still do to caches and to the processor's speed hits both sides alike.

The chain is the time from the input until the card has finished the picture, as somebody at an ordinary computer waits for it:
the work of the frame's own thread, at each wait that the program tells of (`wait`, then `mark`) the work of the helper that
worked longest for it, or all of it divided by the cores, or the time that the program asked a timer for, and then the time that
the card took by its own clock for everything that was sent. Work that nobody waits for is no part of it; what all threads did
is told beside it and may not be more than Rust's. A turn of the app that works on one thread and ends its clock at the last
send is a chain of one stage and needs no marks. Where the frame itself waits for a send before its clock ends, the program tells
that card time with `card_awaited`: it has passed in the wait already and is counted once. Of a mark about a microsecond is left
in a stage; the counting of the threads behind a wait, 45 us for 18 of them, lies between the stages. While nobody times, a wait
that is told of costs at most 0.1 us and work that is said to be aside 0.5.

The chain comes out too long where the thread works on beside its helpers and does not say so (`hand`), where a helper does
something else during a wait and does not say so (`aside`), and where a wait keeps both threads of every core busy. That can cost
Blood a pass; how much of Rust's chain rests on it is printed. It comes out too short by what a wait takes longer than the longest
helper worked: threads that have to be woken, helpers that wait for each other, for a lock, for a driver or for the disk. So Blood
is held against its row twice, by the chain and by the chain with all that passed beyond it. Only the card's time that the frame
waited for explains a longer wait, never that of a send behind which the clock ended. Of what is left the start counts in which
least passed, for each place of a turn, because neighbours hold up some starts and a program all; `tell` and `judge` print how much
is left out by that. A row that holds only without it stays open.

Each start gives one figure: the mean of the ratios of its pairs (of their logarithms) without the lowest and the highest fifth.
Where a row has more inputs than a turn does (the storms), its pairs differ by what they do, and the highest fifth would be its
slowest inputs. There a start gives the ratio of two means over all inputs, each input with all of its rounds, those of the first
turn after the start among them, and nothing is left out. In the two rows of a drag that settles, whose baseline is the slowest
of four sweeps, a turn counts as the slowest of each four. The rows called _p50 are judged by the median of their inputs, because
their baseline is the median (lead, 25 December): each time through all inputs counts as its median by the rank that measure.rs
takes, for both programs, and where that takes several turns a start gives the mean of those. What a median cannot show, inputs or
first turns that are slow, is left to the rows of the mean and of the 95th percentile, and to the first and the slowest round. With
`--at 95` each start gives the 95th percentile of all its rounds.
The result is the mean over the starts, and its 95 percent interval is Student's over the starts, because pairs of the same
programs are not independent of each other. The rule for the pairs was chosen on runs of a program against itself, before Rust and
Blood were paired for the first time. A run counts only if
    the answers of all were equal in every round. Of an operation that may show another hour than the one asked for, only
    rounds with the exact picture have to be, and Blood has to be exact in all of them. If Rust was not, it does the same turns
    once more behind each start's pairs, with as much time as it wants, and its exact pictures are what all others are held
    against. Its share of exact rounds is printed,
    there were answers at all, for a row in every round, and with more than one input not the same one to all of them,
    it was not broken off,
    the control is the Rust program, and its whole interval lies within 3 percent of 1,
    the added work is read back: 10 us within 2 us on both sides, or for a long operation a tenth of it within a fifth, in a row
    with a goal in milliseconds at least a tenth of the goal within a fifth, on the card a tenth more layers,
    the clocks of all three go at the same rate within half a percent (all are converted by the middle one), and no thread ran longer
    than the time that passed.
Otherwise it says so and ends with 3. A row with a goal in milliseconds is judged by Blood's length alone: there the control and
what was added to Rust are only told. For recording_first_open, where Rust takes 85 s a round, `--rust-count 1 --starts 5 --pairs 1
--count 10 --rust-beside` are enough by this: Rust does the first turn of each start and no other, and is held beside every pair by it. With
`--rust-count` alone Rust does fewer rounds than Blood in any row whose inputs fit in a turn, each input as often as every other: for
operations of seconds, beside which it does not matter that only the first round of a turn finds the caches cold.

`together` makes the runs of several rows with the same programs: each start does all of them in one process a side, in an order that
changes from start to start, and each row has its raw file (perf/gate.py). `--seconds` then says how long a row may take of a start:
the first start finds out how many pairs that is, at least four or as many as do all inputs once, and the others do as many.

With `--row` the run is held against that row of operations.toml: on four cores with two threads each, by the chain, at the
row's percentile, a cold row without a round to warm up. Every start does each of the row's `inputs` as often as every other, in
turns of 5 to 20 rounds that go on where the one before ended; `--count` and `--pairs` are only for other turns than these. It ends
with 4 when the row does not hold in it, that is unless
    the upper end of Blood against Rust is at most a tenth, and the upper end of Blood's own length at most a tenth of the
    committed baseline. A row with a goal of the user's own (goal_ms) has that in place of both: for all rounds, for the first
    turns after the start alone, and for the very first rounds after the starts, of which the 95th percentile counts and of fewer
    than twenty the slowest: a percentile of all rounds would leave out the one opening that a user waits for. Where the baseline timed a map that stood still, only the
    comparison with Rust counts.
    Neither the very first round after the start nor the slowest is worse than Rust's,
    Blood holds no more memory than Rust in the same turns, nor than the baseline: of its own and committed, now and at most,
    and of the card. The baseline's own 5 percent are allowed,
    all threads of Blood together do no more than Rust's, in the clock and behind it, until the next round or for 50 ms.
It ends with 3, and the row stays open, neither met nor missed, when it cannot tell, that is unless
    both programs said for every round how often they sent work to the card, and how long the card took for each send,
    there were 100 rounds of Blood or more, and each start did all inputs of the row equally often,
    what holds by the chain holds with all that passed beyond it too,
    no wait stayed untold. The system says whether a thread gave up the processor by itself, however full the computer is. Where
    the frame's thread did so without telling of it, and in any one round more than 20 us passed, or a tenth of the row's goal if
    that is less, the row is open. The place is named, and no other start, run or machine excuses it,
    it was the row's own operation, on a recording that the table names, and the programs were held to four cores.
Without `--row` nothing is called met.

`judge` puts the runs of a row together. An interval says how sure a figure is for the hour it was taken in: the same two
programs came out 7 percent apart within minutes, because other work beside them presses on the caches in another way. So it
takes three runs at different times, and the worst of them counts. One of them has to be made with `--empty-cache`, which fills
the processor's cache with something else before every round, so that nothing passes because this computer has a large one. How
much longer waits took than they should is what the best start of all these runs says; where that still leaves a row open, more
starts help and a free machine doesn't: it has no card, so it cannot show a wait for one or for its driver. The verdict tells the
length with all of it beside the chain's, and how much longer the waits took in the other starts: a large figure at one place is
more likely the program's own, such as a pipeline that is made anew in most starts. A figure also belongs
to one program and not to its source: a change elsewhere in the program made untouched Blood code 1.46 times as fast, because the
compiler decides by the whole program what it optimizes together. So the runs have to be of the same two programs, and the rows
are judged on the finished app as it is released (`python tools/blood.py build ENTRY --final`). A run that counts for nothing
keeps its row open until it is left out.

`chain` prints the chain of one program and with `--wall` the time that passed, the very first turn after the start among it, for
a machine that does nothing else (perf/alone.py). A goal in milliseconds needs three such runs as well, one with
`--empty-cache`: what passed there, where there is no card, and what the card took here have to stay below the goal together, in all
rounds, in the first turns after the start and in the very first rounds, and every picture has to be the exact one. The command finds out by itself whether two threads of the machine share a core, holds
the program to four cores, and looks whether the machine is free while the program waits; `judge` takes no run that was made in
another way, in fewer than 100 rounds or 3 starts, or in which a round has no answer.

`prove` tries the judging on made-up runs, and with a program its clocks, the marks, the rounds that only warm up, the memory
and the work outside the clock on work whose size is known. The harness in the program does that work itself, so every program
that holds it can be tried. `--floors` prints beside a run what an empty send and one triangle over the whole picture take.

Pairs and `prove` belong on Windows itself, where a thread's clock counts cycles. Under Wine 9 it counts the nanoseconds that the
thread ran, and a machine whose speed changes makes them wander by several percent. The runs notice it and count for nothing.
Wine 12 lets no program ask Linux for its clocks: there answers can be compared and nothing timed.

`table` prints the 59 operations of perf/desktop-baseline.toml with what perf/operations.toml says of each.
"""
import argparse
import contextlib
import ctypes
from functools import cache
import hashlib
import json
import math
import os
from pathlib import Path
import random
import shutil
import sys
import time

from pace_judge import ADDED_US, CLOCKS, CORES, FORM, UNTOLD_US, Failed, Run, beside, goal_ms, judge, median, one_of_all, operations, quantile, least_of, row_named, shown, tell
from pace_program import Program, lengths, orders, started_with, threads_a_core
from pace_prove import prove

ADDED_SHARE = 0.1
REST_S = 1.0
LONG_US = 500.0
SHORTEST_TURN, LONGEST_TURN = 5, 20
LEAST_PAIRS, MOST_PAIRS = 4, 24


def identity(command):
    """What a program is known by: a run belongs to one program and not to its source."""
    words = started_with(command)
    file = shutil.which(words[words[0] == "wine"]) or words[words[0] == "wine"]
    return hashlib.sha256(Path(file).read_bytes()).hexdigest()[:16]


@cache
def digest_of(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def recording_of(command):
    """The SHA-256 of the recording that a command names, or none."""
    return next((digest_of(word) for word in started_with(command) if word.lower().endswith(".battleplan") and Path(word).is_file()), None)


def now():
    return time.strftime("%Y-%m-%d %H:%M:%S")


def for_the_row(options, pairs):
    """What a row settles by itself, and turns that do each of its inputs equally often, in at least so many pairs a start."""
    if options.row:
        row = row_named(options.row)
        options.operation = row["number"] if options.operation is None else options.operation
        options.name, options.clock, options.at, options.cores = options.row, "chain", row.get("at", 0), options.cores or CORES
        options.warm, options.inputs = row.get("warm", options.warm), row["inputs"]
    options.goal_ms = row_named(options.row).get("goal_ms", 0) if options.row else 0
    if options.operation is None:
        raise Failed("--operation or --row is missing")
    if options.kind == "run" and options.rust_beside and not options.goal_ms:
        raise Failed("--rust-beside is for a row that is not judged by Rust's length (goal_ms)")
    if not options.count:
        turns = math.ceil(options.inputs / LONGEST_TURN)
        options.count = math.ceil(options.inputs / turns) if turns > 1 else options.inputs * math.ceil(SHORTEST_TURN / options.inputs)
    if options.kind == "run" and options.rust_count and (options.count < options.inputs or options.rust_count % options.inputs):
        raise Failed("--rust-count has to do every input as often as every other, and so has the turn of Blood")
    if not options.pairs and not (options.kind == "run" and options.seconds):
        options.pairs = whole_pairs(options, pairs)


def whole_pairs(options, pairs):
    """So many pairs or a few more, that a start does every input equally often."""
    return math.ceil(pairs / parts(options)) * parts(options)


def parts(options):
    """How many turns it takes to do every input once, or as often as one turn does them all."""
    return max(1, math.ceil(options.inputs / options.count))


def part_of(options, pair):
    """The first input of a turn and how many rounds it has: a start goes through all inputs again and again, so that each is done as
    often as every other, and its last turn is shorter where they do not come out even."""
    begins = pair % parts(options) * options.count
    return options.input + begins, min(options.count, options.inputs - begins) if parts(options) > 1 else options.count


def card_floors(program):
    """The least time that passed for each send that `operations.toml` calls a floor."""
    return {name: min(one["wall"] for one in program.turn(common["operation"], 1, 1, 10)[0]) for name, common in operations()[1]["common"].items() if common.get("floor")}


class Making:
    """A run that is being made: the raw file, how its turns are asked for, and in which order the sides take them."""

    def __init__(self, options, raw, commands):
        self.options, self.raw, self.cores = options, raw, options.cores or CORES
        self.more, self.how = round(options.input * ADDED_SHARE), {"marks": int(options.clock == "chain"), "empty": options.empty_cache, "after": options.after}
        sides = [side for side in commands if side != "rust" or not options.rust_beside]
        sides += [] if options.no_added else [side + "_added" for side in sides]
        self.with_proof = orders(sides, options.seed)
        self.without = orders([side for side in sides if side in ("rust", "blood", "blood_added")], options.seed)

    def write(self, line):
        self.raw.write(json.dumps(line) + "\n")
        self.raw.flush()

    def rounds_of(self, side, count):
        return count if side == "blood" else self.options.rust_count or count

    def turn(self, program, side, at, count, extra=0.0, first=False):
        options = self.options
        warm, rounds = (0, options.warm + self.rounds_of(side, count)) if first else (options.warm, self.rounds_of(side, count))
        done, memory = program.turn(options.operation, at, warm, rounds, extra, **self.how)
        return {"rounds": [lengths(one, self.cores) for one in done], "answers": [one["answer"] for one in done], "memory": memory}

    def first(self, programs, opened, empty):
        """The first turns of a start, with nothing warmed up before them, and how much work is added in the others."""
        options, clock = self.options, self.options.clock
        line = opened | {"floor": {side: median([lengths(one, self.cores).get(clock, 0) for one in empty[side]]) for side in empty}}
        line["first"] = {side: self.turn(program, side, options.input, part_of(options, 0)[1], first=True) for side, program in programs.items()}
        if options.floors:
            line["card_floors"] = {side: card_floors(programs[side]) for side in ("rust", "blood")}
        line["added_ns"] = {}
        for side in ("rust", "blood"):
            length = median([one[clock] for one in line["first"][side]["rounds"][options.warm:]])
            line["added_ns"][side] = max(ADDED_SHARE * options.goal_ms * 1e6, ADDED_SHARE * length if options.added_share or length > LONG_US * 1000 else ADDED_US * 1000)
            if clock == "card":
                line["added_ns"][side] = self.more / options.input * length if options.input else 0
        line["added_ns"]["control"] = line["added_ns"]["rust"]
        self.write(line)
        return line

    def start(self, programs, opened, empty):
        """All that a start does of this run."""
        options, start, line, late, pair = self.options, opened["start"], self.first(programs, opened, empty), {}, 0
        while not options.pairs or pair < options.pairs:
            (at, count), held, began = part_of(options, pair), {"rust": line["first"]["rust"]} if options.rust_beside else {}, time.monotonic()
            for side in next(self.without if pair % options.proof_every else self.with_proof):
                plain = side.removesuffix("_added")
                extra = line["added_ns"][plain] if side != plain else 0
                by_the_card = extra and options.clock == "card"
                held[side] = self.turn(programs[plain], plain, at + self.more if by_the_card else at, count, 0.0 if by_the_card else extra)
            if any(one["behind"] for one in held["rust"]["rounds"]) and not options.rust_beside:
                late[at] = self.rounds_of("rust", count)
            self.write({"start": start, "pair": pair, "at": at, "sides": held})
            pair += 1
            if not options.pairs:
                # The first pair of the first start, with the control in it, which most of the others do without.
                least = parts(options) if parts(options) > 1 else LEAST_PAIRS
                options.pairs = whole_pairs(options, min(MOST_PAIRS, max(least, int(options.seconds / max(1e-3, time.monotonic() - began)))))
        asked = [(at, at, options.warm, count) for at, count in sorted(late.items())]
        if any(one["behind"] for one in line["first"]["rust"]["rounds"]):
            asked.append(("first", options.input, 0, options.warm + self.rounds_of("rust", part_of(options, 0)[1])))
        for name, at, warm, count in asked:
            rounds, _ = programs.get("control", programs["rust"]).turn(options.operation, at, warm, count, settled=True)
            if any(one["behind"] for one in rounds):
                raise Failed("Rust shows another hour even when it may take as long as it wants")
            # Beside a goal every pair holds Rust's first turn, so that turn's exact pictures are those of all.
            for each in {name, *(part_of(options, one)[0] for one in range(options.pairs) if options.rust_beside)}:
                self.write({"start": start, "at": each, "exact": [one["answer"] for one in rounds]})


def started(commands, options, begin, start, marks):
    """The programs of one start with their clocks made one, what is told of them, and rounds in which nothing is done."""
    programs = {}
    try:
        for side in commands:
            programs[side] = begin(commands[side], options.cores * options.threads)
        for program in programs.values():
            program.ready()
        rates = {side: program.hz["thread"] for side, program in programs.items()}
        for program in programs.values():
            program.hz["thread"] = median(list(rates.values()))
        opened = {"start": start, "rates": rates, "given": {side: program.processors for side, program in programs.items()}, "probes": {side: program.probe() for side, program in programs.items()}}
        return programs, opened, {side: programs[side].turn(0, 0, 1, 40, what="known", marks=marks)[0] for side in ("rust", "blood")}
    except BaseException:
        for program in programs.values():
            program.end()
        raise


def together(every, begin=Program):
    """Makes the runs of several rows, or of one operation, whose options name the same programs. In each start one process a side does all of
    them. Ends when a program does: then none of the raw files is whole. Gives back how each run ends."""
    for options in every:
        for_the_row(options, MOST_PAIRS)
    one, began, stamp = every[0], time.monotonic(), now()
    if len({(options.rust, options.blood, options.starts, options.cores, options.threads, options.clock, options.rust_beside) for options in every}) > 1:
        raise Failed("rows that share their programs have to share their starts, cores and clock as well")
    commands = {"rust": one.rust, "blood": one.blood or one.rust} | ({} if one.rust_beside else {"control": one.rust})
    programs_of, recordings = {side: identity(command) for side, command in commands.items()}, {side: recording_of(commands[side]) for side in ("rust", "blood")}
    order = random.Random(one.seed)
    with contextlib.ExitStack() as files:
        made = [Making(options, files.enter_context(open(options.out, "w", encoding="utf-8")), commands) for options in every]
        for each in made:
            options = each.options
            each.write({"kind": "pairs", "form": FORM, "operation": options.operation, "input": options.input, "clock": options.clock, "at": options.at, "name": options.name, "row": options.row, "began": stamp,
                        "processors": os.cpu_count(), "cores": options.cores, "threads": options.threads, "warm": options.warm, "count": options.count, "inputs": options.inputs, "emptied": options.empty_cache, "after": options.after,
                        "blood": options.blood is not None, "commands": commands, "programs": programs_of, "recordings": recordings, "proof_every": options.proof_every})
        for start in range(one.starts):
            programs, opened, empty = started(commands, one, begin, start, made[0].how["marks"])
            try:
                for each in order.sample(made, len(made)):
                    each.start(programs, opened, empty)
            finally:
                for program in programs.values():
                    program.end()
        for each in made:
            each.write({"ended": now()})
    print(f"{', '.join(str(options.out) for options in every)}: {one.starts} starts in {time.monotonic() - began:.0f} s")
    return [tell(Run.read(options.out))["code"] for options in every]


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
    """What must run one after another, and on a free machine the time that passed. The run says how many threads of the machine do
    share a core, and not how many somebody asked for."""
    for_the_row(options, 10)
    a_core = threads_a_core() if options.wall else options.threads or 2
    threads = options.threads or a_core
    print(f"{options.program}\n  operation {options.operation}, input {options.input}, for {options.cores} cores with {threads} threads each")
    found, starts, others, peaks, resting = {"counted": [], "plain": [], "first": []}, [], [], [], []

    def busy_for(seconds):
        idle, whole = machine_ticks()
        time.sleep(seconds)
        idle2, whole2 = machine_ticks()
        return 1 - (idle2 - idle) / max(whole2 - whole, 1e-9)

    with open(options.out or os.devnull, "w", encoding="utf-8") as raw:
        def write(line):
            raw.write(json.dumps(line) + "\n")

        write({"kind": "free", "form": FORM, "row": options.row, "operation": options.operation, "input": options.input, "inputs": options.inputs, "command": options.program, "program": identity(options.program),
               "recordings": {"blood": recording_of(options.program)}, "cores": options.cores, "threads": a_core, "warm": options.warm, "count": options.count, "emptied": options.empty_cache, "began": now()})
        for start in range(options.starts):
            program = begin(options.program, options.cores * threads).ready()
            resting.append(busy_for(REST_S))
            starts.append([])
            write({"start": start, "resting": resting[-1], "given": program.processors})
            try:
                for at in range(options.pairs):
                    asked, many = part_of(options, at)
                    for marked in ((0, 1) if options.wall else (1,)):
                        first = not at and marked == int(not options.wall)
                        warm, count = (0, options.warm + many) if first else (options.warm, many)
                        idle, whole = machine_ticks()
                        rounds, memory = program.turn(options.operation, asked, warm, count, marks=marked, empty=options.empty_cache)
                        idle2, whole2 = machine_ticks()
                        told = [lengths(one, options.cores) for one in rounds]
                        found["counted" if marked else "plain"] += told
                        found["first"] += told if first else []
                        write({"start": start, "at": asked, "marked": marked, "first": first, "rounds": told, "answers": [one["answer"] for one in rounds]})
                        if marked:
                            starts[-1].append(told)
                        else:
                            peaks.append(memory["peak_committed"])
                            if whole2 > whole:
                                others.append(max(0.0, 1 - (idle2 - idle + sum(one["process"] for one in rounds) / 1e9) / (whole2 - whole)))
            finally:
                program.end()
        write({"ended": now()})
    counted, plain = found["counted"], found["plain"]
    for place in range(max(len(one["stages"]) for one in counted)):
        there = [one["stages"][place] for one in counted if len(one["stages"]) > place]
        print(f"  stage {place + 1}{', a wait' if any(waited for *_, waited in there) else ''}: {shown(1000 * median([needed for _, needed, *_ in there]))}, {shown(1000 * min(passed for passed, *_ in there))} passed at least"
              + (f", in {len(there)} of {len(counted)} rounds" if len(there) < len(counted) else ""))
    long, cards = [one["chain"] for one in counted], [one["card"] for one in counted]
    print(f"  one after another{', the card with it' if any(cards) else ''}: median {shown(median(long))}, 95th {shown(quantile(long, 0.95))}, "
          f"of {shown(median([one['process'] for one in counted]))} work in all threads" + (f" and {shown(median(cards))} of the card" if any(cards) else ""))
    more, waits = list(least_of(starts).values()), [one["untold"] for one in counted if one["untold"] > UNTOLD_US * 1000]
    if waits:
        print(f"  A WAIT THAT NOBODY TOLD OF in {len(waits)} of the {len(counted)} rounds, {shown(median(waits))} at the median of those, {shown(max(waits))} at most")
    print(f"  the waits it told of took {shown(median(more))} longer than what they were for, {shown(max(more))} at most, in the best of {len(starts)} starts")
    late = sum(bool(one["behind"]) for one in (*counted, *plain))
    if late:
        print(f"  NOT THE EXACT PICTURE in {late} of {len(counted) + len(plain)} rounds")
    if options.wall:
        walls, firsts = [one["wall"] for one in plain], [one["wall"] for one in found["first"]]
        print(f"  passed, without a card: median {shown(median(walls))}, 95th {shown(quantile(walls, 0.95))}, slowest {shown(max(walls))}; in the first turn after the start median {shown(median(firsts))}, slowest {shown(max(firsts))}")
        print(f"  the machine was busy for {median(resting):.1%} of the time while the program waited. While it worked others, Wine among them, had {median(others or [0]):.1%} at the median; memory at most {max(peaks) / 1048576:.0f} MiB")
        print(f"  passed / one after another: {median(walls) / median(long):.3f}")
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
        print(f"\n{one['number']} {one['name']}\n  Rust {one['baseline_ms']} ms (+-{one['spread_ms']}), {goal}{' at the 95th percentile' if one.get('at') == 95 else ''}, {one['inputs']} input{'s' * (one['inputs'] > 1)}{f', the {one_of_all(one)[0]} counts' if one_of_all(one)[0] else ''}")
        for key in ("times", "fault", "beside", "unit", "call", "script", "needs", "now", "provides"):
            if one.get(key):
                print(f"  {key}: {', '.join(one[key]) if isinstance(one[key], list) else one[key]}")
        print(f"  memory: at most {', '.join(f'{name} {mib}' for name, mib in one['memory_mib'].items())}, and no more than Rust, on the card too")
        if "beside_inputs" in one:
            other = beside(one)
            print(f"  --row \"{other['name']}\": operation {other['number']}, {other['inputs']} input{'s' * (other['inputs'] > 1)}, {'goal ' + str(other['goal_ms']) + ' ms' if other.get('goal_ms') else 'goal a tenth of what Rust takes in the same run'}")
    print("\nwhat an app has to provide, once for all rows:")
    for name, one in ours["provides"].items():
        print(f"  {name} ({one['unit']}): {one['what']}\n    in Rust: {one['rust']}")
    print("\noperations that every program answers:")
    for name, one in ours["common"].items():
        print(f"  {one['operation']} {name}: {one['what']}")
    print("\nrecordings that a row may be judged on, by their SHA-256:")
    for held, what in ours["recording"]["files"].items():
        print(f"  {held[:12]} {what}")
    print(f"\n{len(rows)} operations; {sum(one['blood_now'] for one in rows)} can be measured whole in Blood now, {sum(bool(one.get('now')) for one in rows)} in part")
    return 0


def read_words(words=None):
    """The options of a command line, for `main` and for `together`."""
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
    one.add_argument("--rust-count", type=int, default=0, help="rounds in a turn of Rust, fewer than Blood's --count where Rust takes seconds")
    one.add_argument("--rust-beside", action="store_true", help="Rust only stands beside a goal of the user's own: it does the first turn of each start alone, without a control")
    one.add_argument("--proof-every", type=int, default=1, help="the control and the work added to Rust are in one pair of so many")
    one.add_argument("--seconds", type=float, default=0, help="as many pairs as a start does in so long, found out in the first")
    one.add_argument("--seed", type=int, default=1)
    one.add_argument("--at", type=int, default=0, help="judge by this percentile instead of the mean")
    two = kinds.add_parser("chain")
    two.add_argument("--program", required=True)
    two.add_argument("--wall", action="store_true")
    two.add_argument("--out", help="for judge")
    for each, starts, cores, threads in ((one, 20, 0, 2), (two, 6, CORES, 0)):
        each.add_argument("--row", help='hold the run against this row of operations.toml, or with "NAME beside" against what stands beside it')
        each.add_argument("--operation", type=int, help="the row's number if left out")
        each.add_argument("--input", type=int, default=0)
        each.add_argument("--starts", type=int, default=starts)
        each.add_argument("--pairs", type=int, default=0, help="turns of a start; if left out, enough to do all inputs equally often")
        each.add_argument("--warm", type=int, default=1)
        each.add_argument("--count", type=int, default=0, help="rounds in a turn; if left out, by the number of inputs")
        each.add_argument("--cores", type=int, default=cores)
        each.add_argument("--inputs", type=int, default=1, help="how many different inputs follow each other from --input on; a row knows its own")
        each.add_argument("--threads", type=int, default=threads, choices=(0, 1, 2), help="of a core; `chain --wall` finds out by itself")
        each.add_argument("--empty-cache", action="store_true", help="fill the processor's cache with something else before every round")
    three = kinds.add_parser("prove")
    three.add_argument("--program")
    three.add_argument("--card", action="store_true")
    for name in ("tell", "judge"):
        kinds.add_parser(name).add_argument("raw", nargs="+")
    four = kinds.add_parser("table")
    four.add_argument("--json", action="store_true")
    four.add_argument("--check", action="store_true")
    return parser.parse_args(words)


def main(words=None, begin=Program):
    """`begin` starts a program; the self-test has one that starts nothing."""
    options = read_words(words)
    try:
        match options.kind:
            case "tell":
                return max(tell(Run.read(path))["code"] for path in options.raw)
            case "judge":
                return judge([[json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines()] for path in options.raw])
            case "prove":
                return prove(options.program, options.card)
            case "run":
                return together([options], begin)[0]
        return {"chain": chain, "table": table}[options.kind](options, begin)
    except Failed as failed:
        print(failed, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
