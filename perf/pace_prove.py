"""Shows that perf/pace.py counts and judges right: the judging on made-up runs whose answer is known, the clocks of a program on
work whose size is known. The programs do that work through the harness itself, so any program that holds it can be tried.
"""
import itertools
import math
import random

import pace_judge
from pace_judge import CORES, COUNTS, FOR_NOTHING, NOT_MET, Failed, Run, interval, median, middle, quantile, row_named, shown, student, tell
from pace_program import Program, lengths, orders

NOTHING, ONE, TWO, CHAIN, FIRST_IS_LONG, KEEPS, THREADS_END, TAKES_AND_GIVES, HANDS_OVER, WORKS_LATER, WAITS_UNTOLD, READS_A_FIELD, UNEVEN_STAGES = range(13)
SAID = "f23b0fd46474a52f"
SIDES = ("rust", "blood", "control", "rust_added", "blood_added")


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


def made_up(ratio=0.08, rust_ms=1.0, row=None, clock="thread", at=0, control=1.0, added=1.0, rates=1.0, past=0.5, answers=None, behind=None, settled=None, walk=False,
            starts_scatter=0.0, tail=(1.0, 1.0), memory=(100.0, 80.0), peak=None, card=(0.0, 0.0), outside=(0.0, 0.0), waits_ms=0.0, cores=CORES, emptied=False, began="2026-01-01 10:00:00",
            ended="2026-01-01 10:10:00", programs=None):
    """The lines of a run made up of these. Pairs are (Rust, Blood). `answers` and `behind` are functions of side, pair and round,
    `tail` is how much longer one round in ten takes, `peak` what was held at most, in MiB like `memory` and `card`."""
    rng = random.Random(3)
    peak = peak or memory
    base = {"rust": rust_ms, "blood": rust_ms * ratio, "control": rust_ms * control, "rust_added": rust_ms, "blood_added": rust_ms * ratio}
    more = {"rust_added": 0.1 * rust_ms, "blood_added": 0.1 * rust_ms * ratio * added}
    said, off = answers or (lambda side, pair, place: "a"), behind or (lambda side, pair, place: 0)
    names = {"rust": "r", "blood": "b", "control": "r", "rust_added": "r", "blood_added": "b"} | (programs or {})
    lines = [{"kind": "pairs", "operation": 0, "input": 0, "clock": clock, "at": at, "name": row or "made up", "row": row, "began": began, "count": 10, "cores": cores, "emptied": emptied,
              "walk": walk, "blood": True, "programs": names}]
    for start in range(20):
        lines.append({"start": start, "probes": {side: (100.0, 1.0) for side in SIDES}, "rates": {side: 4.7e9 * (rates if side == "blood" else 1) for side in SIDES},
                      "floor": dict.fromkeys(("rust", "blood"), 200.0), "added_ns": {"rust": rust_ms * 1e5, "blood": rust_ms * ratio * 1e5}})
        shift = math.exp(rng.gauss(0, starts_scatter))
        for pair in range(6):
            held = {}
            for side in SIDES:
                ours = side.startswith("blood")
                rounds = []
                for place in range(10):
                    length = 1e6 * (base[side] * rng.gauss(1, 0.01) * (shift if ours else 1) * (tail[ours] if place == 9 else 1) + more.get(side, 0))
                    rounds.append({**dict.fromkeys(("thread", "process", "chain"), length), "wall": length / past, "passed": length / past + waits_ms * 1e6, "card": 0.0,
                                   "outside": outside[ours] * 1e6, "behind": off(side, pair, place)})
                mib = {"private": memory[ours], "committed": memory[ours], "peak_private": peak[ours], "peak_committed": peak[ours], "card": card[ours]}
                held[side] = {"rounds": rounds, "answers": [said(side, pair, place) for place in range(10)], "memory": {name: value * 1048576 for name, value in mib.items()}}
            lines.append({"start": start, "pair": pair, "at": 0, "sides": held})
        if settled:
            lines.append({"start": start, "at": 0, "exact": [settled] * 10})
    return [*lines, {"ended": ended}]


def quiet(*_):
    pass


def prove_judging(check):
    check("made-up runs whose interval holds the true ratio", held_by_interval(1000, 0.1), 0.95, 0.03)
    check("standard errors to each side with 20 starts", student(20), 2.093, 0.002)
    check("the 95th of a hundred", quantile(range(1, 101), 0.95), 95, 0)
    check("the middle of 1, 2, 3, 4 and 100", middle([100, 1, 3, 2, 4]), 3, 0)
    first = list(itertools.islice(orders(["a", "b", "c", "d", "e"], 1), 240))
    check("how often a side comes first in 240 orders, at least and at most", max(abs(sum(one[place] == side for one in first) - 48) for side in "abcde" for place in range(5)), 0, 0)
    check("orders that are not followed by their reverse", sum(first[at] != first[at + 1][::-1] for at in range(0, 240, 2)), 0, 0)
    made = {"thread": 0, "wall": 0, "process": 0, "outside": 0, "behind": 0, "card": 7e6, "stages": [{"wall": 9e6, "busiest": 3e6, "total": 8e6, "timer": 0.0}, {"wall": 1e6, "busiest": 1e6, "total": 6e6, "timer": 0.0},
                                                                                                     {"wall": 5e6, "busiest": 0.0, "total": 0.0, "timer": 4e6}]}
    check("a made-up round of 3, 1.5 and 4 ms and 7 on the card, by the chain, ms", lengths(made, 4)["chain"] / 1e6, 15.5, 0)
    plain = tell(Run(made_up()), quiet)
    check("a made-up run of 0.08: the ratio", plain["ratio"], 0.08, 0.001)
    check("a made-up run of 0.08: Rust's length, ms", plain["length_rust"][0] / 1e6, 1.0, 0.005)
    check("a made-up run of 0.08: private memory beside Rust", plain["memory"]["private"][0], 0.8, 0.0001)
    high = tell(Run(made_up(at=95, tail=(1.0, 3.0))), quiet)
    check("the ratio at the 95th percentile when a tenth of Blood's rounds takes three times as long", high["ratio"], 0.24, 0.006)
    check("Blood's length at the 95th percentile then, ms", high["length_blood"][0] / 1e6, 0.24, 0.006)

    def ends(what, wanted, **changes):
        code = tell(Run(made_up(**changes)), quiet)["code"]
        check(f"a made-up run with {what}: how it ends", code, wanted, 0)

    ends("nothing wrong", COUNTS)
    ends("a control of 1.05", FOR_NOTHING, control=1.05)
    ends("Blood as the control", FOR_NOTHING, programs={"control": "b"})
    ends("another program in the place of the one that has more to do", FOR_NOTHING, programs={"blood_added": "r"})
    ends("half of the added work", FOR_NOTHING, added=0.5)
    ends("a clock that is three hundredths off", FOR_NOTHING, rates=1.03)
    ends("a thread that ran longer than the time", FOR_NOTHING, past=1.1)
    ends("other answers in one round of Blood", FOR_NOTHING, answers=lambda side, pair, place: "b" if side == "blood" and (pair, place) == (3, 7) else "a")
    ends("no answers", FOR_NOTHING, answers=lambda *_: None)
    ends("no answers of Blood", FOR_NOTHING, answers=lambda side, *_: None if side.startswith("blood") else "a")
    ends("one answer to every input", FOR_NOTHING, walk=True)
    ends("an answer to each input", COUNTS, walk=True, answers=lambda side, pair, place: str(pair))
    late = {"behind": lambda side, pair, place: 0 if side.startswith("blood") else (pair + place + len(side)) % 3 * 24}
    late["answers"] = lambda side, pair, place: "old" if late["behind"](side, pair, place) else "a"
    ends("Rust an hour behind now and then, and its exact pictures known", COUNTS, settled="a", **late)
    ends("Rust behind, and nobody knows the exact pictures", FOR_NOTHING, **late)
    ends("Rust behind, and Blood's pictures are others than the exact ones", FOR_NOTHING, settled="c", **late)
    ends("Blood behind once", FOR_NOTHING, settled="a", behind=lambda side, pair, place: int(side == "blood" and (pair, place) == (3, 7)))
    share = tell(Run(made_up(settled="a", **late)), quiet)["exact_rust"]
    check("the share of Rust's exact rounds then", share, 1 / 3, 0.02)
    prove_rows(check)


def prove_rows(check):
    """Each condition of a row fails by itself in one made-up run, and in no other."""
    ordinary, drag, still = (row_named(name) for name in ("dashboard_page_switch_cold", "map_drag_cold_p50", "map_pan_warm_p50"))

    def row_run(row, share_of_baseline, **changes):
        return made_up(**{"row": row["name"], "clock": "chain", "at": row.get("at", 0), "rust_ms": row["baseline_ms"] * share_of_baseline, "past": 0.9} | changes)

    def fails(what, wanted, row, share_of_baseline, **changes):
        told = tell(Run(row_run(row, share_of_baseline, **changes)), quiet)
        found = {name for name, holds in told.get("conditions", {"the run counts for nothing": False}).items() if not holds}
        check(f"{row['name']}, {what}: conditions that fail are {', '.join(sorted(wanted)) or 'none'}", len(found ^ wanted), 0, 0)
        check(f"{row['name']}, {what}: how it ends", told["code"], NOT_MET if wanted else COUNTS, 0)

    fails("a run that is right", set(), ordinary, 0.8)
    fails("Rust ten times slower than its baseline", {"a tenth of the baseline"}, ordinary, 10, ratio=0.0865)
    fails("a seventh of Rust", {"a tenth of Rust"}, ordinary, 0.5, ratio=0.15)
    fails("0.099 of Rust, give or take", {"a tenth of Rust"}, ordinary, 0.5, ratio=0.098, starts_scatter=0.06)
    fails("three times Rust's memory", {"memory beside Rust"}, ordinary, 0.8, memory=(100, 300))
    fails("a third of Rust's memory", set(), ordinary, 0.8, memory=(300, 100))
    fails("more only while it works", {"memory beside Rust"}, ordinary, 0.8, memory=(100, 100), peak=(110, 300))
    fails("more memory of the card", {"memory beside Rust"}, ordinary, 0.8, card=(100, 120))
    fails("less memory than Rust now, more than the baseline", {"memory of the baseline"}, ordinary, 0.8, memory=(1000, 900))
    fails("work behind the clock", {"work outside the clock"}, ordinary, 0.8, outside=(0.0, 1.0))
    fails("as much work behind the clock as Rust", set(), ordinary, 0.8, outside=(1.0, 1.0))
    fails("20 ms that nobody explains", {"no wait untold"}, ordinary, 0.8, waits_ms=20)
    fails("all cores", {"held to four cores"}, ordinary, 0.8, cores=0)
    fails("half of Rust and below 4 ms", set(), drag, 3, ratio=0.5)
    fails("9 ms in every tenth frame", {"the goal"}, drag, 3, ratio=0.3, tail=(1.0, 5.0))
    fails("ten times the old baseline, which stood still", set(), still, 100, ratio=0.09)
    fails("a fifth of Rust", {"a tenth of Rust"}, still, 1, ratio=0.2)
    times = [{"began": f"2026-01-01 1{at}:00:00", "ended": f"2026-01-01 1{at}:10:00"} for at in range(3)]
    good = [row_run(ordinary, 0.8, emptied=at == 1, **time) for at, time in enumerate(times)]

    def judged(what, wanted, files):
        check(f"{what}: how the row is judged", pace_judge.judge(files, quiet), wanted, 0)

    def on_a_free_machine(passed_ms, others=0.001, chain_ms=3.0, waited_ms=3.1):
        return [{"kind": "free", "row": drag["name"], "program": "b", "others": [others] * 3}, *({"chain": chain_ms * 1e6, "passed": waited_ms * 1e6} for _ in range(20)), *({"wall": passed_ms * 1e6} for _ in range(20))]

    judged("three right runs, one with the cache emptied", COUNTS, good)
    judged("two runs", FOR_NOTHING, good[:2])
    judged("three runs, the cache never emptied", FOR_NOTHING, [good[0], good[2], row_run(ordinary, 0.8, began="2026-01-01 14:00:00")])
    judged("three runs, two at the same time", FOR_NOTHING, [good[0], good[1], row_run(ordinary, 0.8, **times[0])])
    judged("a fourth run that is worse", NOT_MET, [*good, row_run(ordinary, 0.5, ratio=0.15, began="2026-01-01 14:00:00")])
    judged("a run of another program", NOT_MET, [*good[:2], row_run(ordinary, 0.8, programs={"blood": "c", "blood_added": "c"}, **times[2])])
    judged("a wait that nobody explains", FOR_NOTHING, [*good[:2], row_run(ordinary, 0.8, waits_ms=20, **times[2])])
    drags = [row_run(drag, 3, ratio=0.5, emptied=at == 1, **time) for at, time in enumerate(times)]
    judged("a goal in milliseconds without a free machine", FOR_NOTHING, drags)
    judged("a goal in milliseconds, 3.2 ms pass on a free machine", COUNTS, [*drags, on_a_free_machine(3.2)])
    judged("a goal in milliseconds, 4.4 ms pass on a free machine", NOT_MET, [*drags, on_a_free_machine(4.4)])
    judged("a goal in milliseconds, others work on the free machine", FOR_NOTHING, [*drags, on_a_free_machine(3.2, others=0.2)])
    waits = [*drags[:2], row_run(drag, 3, ratio=0.5, waits_ms=20, **times[2])]
    judged("a wait that nobody explains and that a free machine does not show", COUNTS, [*waits, on_a_free_machine(3.2)])
    judged("a wait that nobody explains, on a free machine too", FOR_NOTHING, [*waits, on_a_free_machine(3.2, chain_ms=0.5)])


def prove_clocks(check, program, with_card):
    def least(rounds, clock="thread"):
        return min(one[clock] for one in rounds)

    def known(kind, warm=1, count=60, **more):
        rounds, memory = program.turn(kind, 0, warm, count, what="known", **more)
        return [lengths(one, CORES) for one in rounds], memory

    check("processors it was given", program.processors, 2 * CORES, 0)
    said, _ = program.turn(1004, 0, 1, 5, marks=1)
    check("what a program says: stages, answer, hours behind, card", sum((len(one["stages"]), one["answer"], one["behind"], one["card"]) == (3, SAID, (at + 1) % 3, 5000.0) for at, one in enumerate(said)), 5, 0)
    check("what a program says: the timer of the second stage, ms", max(abs(one["stages"][1]["timer"] - 3e6) + one["stages"][0]["timer"] + one["stages"][2]["timer"] for one in said) / 1e6, 0, 0)
    said, _ = program.turn(1004, 0, 1, 5, settled=True)
    check("hours behind when every picture has to be the exact one", sum(one["behind"] for one in said), 0, 0)
    nothing, _ = program.probe()
    check("two readings of the clock, us", nothing / 1000, 0.5, 0.5)
    empty, _ = known(NOTHING, marks=1)
    check("an empty round by the chain, us", middle([one["chain"] for one in empty]) / 1000, 1.0, 1.0)
    one, _ = known(ONE)
    unit = least(one)
    print(f"  one unit is {shown(unit)}")
    check("rounds that come back", len(one), 60, 0)
    check("time that passed / time the thread ran, at best", min(each["wall"] / each["thread"] for each in one), 1.0, 0.02)
    check("all threads / the own one when only that works", least(one, "process") / unit, 1.0, 0.02)
    two, _ = known(TWO)
    check("two units / one", least(two) / unit, 2.0, 0.04)
    found = []
    for _ in range(12):
        plain, more = least(known(ONE, count=8)[0]), least(known(ONE, count=8, extra_ns=200_000)[0])
        found.append((more - plain) / 1000 / program.probe()[1])
    check("200 us added, at the processor's speed of now, us", middle(found), 200.0, 10.0)
    cold, _ = known(FIRST_IS_LONG, warm=0, count=20)
    check("the first round of a turn that begins cold, units", cold[0]["thread"] / unit, 5.0, 1.0)
    warm, _ = known(FIRST_IS_LONG, count=20)
    check("the dearest round when one warms up, units", max(each["thread"] for each in warm) / unit, 1.0, 1.0)
    side, _ = known(CHAIN, marks=1)
    check("stages between the marks", len(side[0]["stages"]), 3, 0)
    check("all threads of a round with marks, units", min(sum(stage[2] for stage in each["stages"]) for each in side) * 1000 / unit, 5.0, 0.25)
    check("one unit, two side by side, 3 ms of a timer: ms", least(side, "chain") / 1e6, 3 * unit / 1e6 + 3, 0.1 * unit / 1e6)
    longer, _ = known(CHAIN, extra_ns=1_000_000, marks=1)
    check("1 ms added to a chain, ms", (least(longer, "chain") - least(side, "chain")) / 1e6, 1.0, 0.1)
    plain, _ = known(CHAIN)
    check("the own thread beside two helpers and a timer, units", least(plain) / unit, 1.0, 0.1)
    check("all threads without marks, units", least(plain, "process") / unit, 5.0, 0.25)
    short, _ = known(THREADS_END, marks=1)
    check("one unit, then threads of one, two and three that end: units", least(short, "chain") / unit, 4.0, 0.2)
    uneven, _ = known(UNEVEN_STAGES, count=10, marks=1)
    check("stages of rounds that take turns", sum(len(each["stages"]) for each in uneven), 25, 0)
    handed, _ = known(HANDS_OVER, marks=1)
    check("one unit handed to a helper without a mark: the chain, units", least(handed, "chain") / unit, 1.0, 0.05)
    check("one unit handed to a helper: the own thread, units", least(handed) / unit, 0.0, 0.05)
    later, _ = known(WORKS_LATER, count=20)
    check("a helper's unit behind the clock, units inside", least(later, "process") / unit, 1.0, 0.05)
    check("a helper's unit behind the clock, units outside", median([one["outside"] for one in later]) / unit, 1.0, 0.1)
    last, _ = known(WORKS_LATER, count=1, after=50)
    check("a helper's unit behind the last round, units outside", last[0]["outside"] / unit, 1.0, 0.25)
    waits, _ = known(WAITS_UNTOLD, count=20, marks=1)
    check("3 ms that nobody told of: what passed is known for a wait", float(all(pace_judge.is_untold(each["passed"], each["chain"]) for each in waits)), 1, 0)
    check("work without a wait: what passed is known for a wait", float(pace_judge.is_untold(*min(((each["passed"], each["chain"]) for each in known(ONE, marks=1)[0]), key=lambda two: two[0] - two[1]))), 0, 0)
    kept, emptied = [], []
    for _ in range(6):
        kept += known(READS_A_FIELD, count=4)[0]
        emptied += known(READS_A_FIELD, count=4, empty=True)[0]
    check("4 MiB read out of order once the cache is emptied, against before: at least twice", float(least(emptied) > 2 * least(kept)), 1, 0)
    _, before = known(ONE, warm=0, count=1)
    _, taken = known(TAKES_AND_GIVES, warm=0, count=1, marks=1)
    for name in ("private", "committed"):
        check(f"256 MiB taken and given back: {name}, at most and now, MiB", (taken["peak_" + name] - taken[name]) / 1048576, 256, 5)
        check(f"256 MiB taken and given back: {name}, now and before, MiB", (taken[name] - before[name]) / 1048576, 0, 5)
    _, after = known(KEEPS, warm=0, count=1)
    check("64 MiB kept: private, MiB", (after["private"] - taken["private"]) / 1048576, 64, 3)
    check("64 MiB kept: committed, MiB", (after["committed"] - taken["committed"]) / 1048576, 64, 5)
    if with_card:
        prove_card(check, program)


def prove_card(check, program):
    """On work whose size fits the card: as many layers as take it about four milliseconds."""
    trial, _ = program.turn(1005, 20, 3, 5)
    layers = max(20, min(2000, round(20 * 4e6 / middle([one["card"] for one in trial]))))
    print(f"  {layers} layers take the card about 4 ms")
    ratios = []
    for at in range(30):
        pair = {count: program.turn(1005, count, 3, 5) for count in ((layers, 2 * layers) if at % 2 else (2 * layers, layers))}
        ratios.append(math.fsum(one["card"] for one in pair[2 * layers][0]) / math.fsum(one["card"] for one in pair[layers][0]))
    check("twice the layers / once by the card's clock", middle(ratios), 2.0, 0.1)
    held = pair[layers][1]
    long, _ = program.turn(1005, 4 * layers, 3, 20)
    check("the card's time / the time that passed, at best", max(one["card"] / one["wall"] for one in long), 0.9, 0.12)
    _, kept = program.turn(1006, 256, 0, 1)
    check("256 MiB kept on the card, MiB", (kept["card"] - held["card"]) / 1048576, 256, 8)


def prove(command, with_card):
    faults = []

    def check(what, found, wanted, within):
        good = abs(found - wanted) <= within
        print(f"  {'ok  ' if good else 'FAIL'} {what}: {found:.3f}, expected {wanted:.3f} +- {within:.3f}")
        if not good:
            faults.append(what)

    prove_judging(check)
    if command:
        program = Program(command, 2 * CORES)
        try:
            prove_clocks(check, program, with_card)
        finally:
            program.end()
    elif with_card:
        raise Failed("--card needs a program")
    print("  the harness counts right" if not faults else f"  THE HARNESS IS WRONG in {len(faults)}: " + "; ".join(faults))
    return FOR_NOTHING if faults else 0
