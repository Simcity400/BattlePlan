"""Shows that perf/pace.py counts and judges right: the judging on made-up runs whose answer is known, the commands on made-up
programs, the clocks of a real program on work whose size is known. The harness in the program does that work itself, so any
program that holds it can be tried.
"""
from collections import deque
import contextlib
import io
import itertools
import json
import math
from pathlib import Path
import random
import tempfile

import pace_judge
from pace_judge import CORES, COUNTS, FOR_NOTHING, FORM, NOT_MET, Failed, Run, interval, median, middle, quantile, row_named, shown, student, tell
from pace_program import COUNT_STAGES, EMPTY_CACHE, SETTLED, Program, lengths, orders

NOTHING, ONE, TWO, CHAIN, FIRST_IS_LONG, KEEPS, THREADS_END, TAKES_AND_GIVES, HANDS_OVER, WORKS_LATER, WAITS_UNTOLD, READS_A_FIELD, UNEVEN_STAGES, OTHERS_WORK_ON, OTHERS_WORK_ASIDE, SIDE_BY_SIDE, HANDED_UNSAID, HANDED_TWICE, WAITS_SO_LONG, WAITS_TWICE = range(20)
SAID = "f23b0fd46474a52f"
PROGRAMS = ("rust", "blood", "control")
SIDES = (*PROGRAMS, *(side + "_added" for side in PROGRAMS))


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
            starts_scatter=0.0, tail=(1.0, 1.0), memory=(100.0, 80.0), peak=None, card=(0.0, 0.0), card_ms=(0.0, 0.0), sends=(1, 1), cards=(1, 1), others=(1.0, 1.0), outside=(0.0, 0.0), untold_ms=None,
            starts=20, pairs=6, count=10, cores=CORES, given=None, emptied=False, began="2026-01-01 10:00:00", ended="2026-01-01 10:10:00", programs=None, spikes=None, first=None, operation=0, asked=0, recording="r"):
    """The lines of a run made up of these. Pairs are (Rust, Blood). `answers` and `behind` are functions of side, pair and round,
    `untold_ms` one of side, pair, round and start: what passes in it that nothing accounts for, and whether that is in a wait. The
    pair of the first turn after the start is "first". `starts_scatter` is how far Blood's starts lie to both sides, `tail` how much
    longer one round in ten takes, `peak` what was held at most, in MiB like `memory` and `card`. `card_ms` is how much of a round the
    card takes, `sends` and `cards` how many sends and times of it a program tells of, `others` how much more all threads do than the
    chain says. `spikes` names for a side the one round of a start, by pair and place, that takes so many times as long, `first` how
    much longer the first round after the start takes."""
    rng = random.Random(3)
    peak = peak or memory
    base = {"rust": rust_ms, "blood": rust_ms * ratio, "control": rust_ms * control}
    more = {"rust_added": 0.1 * rust_ms, "control_added": 0.1 * rust_ms, "blood_added": 0.1 * rust_ms * ratio * added}
    said, off = answers or (lambda side, pair, place: "a"), behind or (lambda side, pair, place: 0)
    names = {"rust": "r", "blood": "b", "control": "r"} | (programs or {})
    lines = [{"kind": "pairs", "form": FORM, "operation": operation, "input": asked, "clock": clock, "at": at, "name": row or "made up", "row": row, "began": began, "count": count, "warm": 0, "cores": cores, "threads": 2,
              "emptied": emptied, "walk": walk, "blood": True, "programs": names, "recordings": {"rust": recording, "blood": recording}}]

    def turn(side, start, pair):
        ours, rounds = side.startswith("blood"), []
        where, factor = (spikes or {}).get(side, (None, 1))
        shift = math.exp(starts_scatter if start % 2 else -starts_scatter) if ours else 1
        for place in range(count):
            slower = shift * (tail[ours] if place == 9 else 1) * (factor if (pair, place) == where else 1) * (first or {}).get(side, 1) ** (pair == "first" and place == 0)
            length = 1e6 * (base[side.removesuffix("_added")] * rng.gauss(1, 0.01) * slower + more.get(side, 0))
            on_card = length if clock == "card" else card_ms[ours] * 1e6
            waits_ms, waited = untold_ms(side, pair, place, start) if untold_ms else (0, 0)
            stages = [[(length - on_card) / 1e3 * 1.01 + waits_ms * 1e3 * (not waited), (length - on_card) / 1e3, length / 1e3, 0], [waits_ms * 1e3 * waited, 0.0, 0.0, 1]]
            rounds.append({**dict.fromkeys(("thread", "process", "chain"), length), "process": length * others[ours], "wall": length / past, "passed": 1e3 * (stages[0][0] + stages[1][0]), "card": on_card,
                           "cards": cards[ours], "sent": sends[ours], "outside": outside[ours] * 1e6, "behind": off(side, pair, place), "stages": stages})
        mib = {"private": memory[ours], "committed": memory[ours], "peak_private": peak[ours], "peak_committed": peak[ours], "card": card[ours]}
        return {"rounds": rounds, "answers": [said(side, pair, place) for place in range(count)], "memory": {name: value * 1048576 for name, value in mib.items()}}

    for start in range(starts):
        lines.append({"start": start, "probes": {side: (100.0, 1.0) for side in PROGRAMS}, "rates": {side: 4.7e9 * (rates if side == "blood" else 1) for side in PROGRAMS},
                      "given": {side: 2 * CORES for side in PROGRAMS} | (given or {}), "first": {side: turn(side, start, "first") for side in PROGRAMS},
                      "floor": dict.fromkeys(("rust", "blood"), 200.0), "added_ns": {"rust": rust_ms * 1e5, "blood": rust_ms * ratio * 1e5}})
        lines += [{"start": start, "pair": pair, "at": 0, "sides": {side: turn(side, start, pair) for side in SIDES}} for pair in range(pairs)]
        if settled:
            lines += [{"start": start, "at": each, "exact": [settled] * count} for each in (0, "first")]
    return [*lines, *([{"ended": ended}] if ended else [])]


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

    def stage(before, waited=0, after=0.0, busiest=0.0, helpers=0.0, timer=0.0):
        return {"wall": 9e6, "before": before * 1e6, "after": after * 1e6, "busiest": busiest * 1e6, "helpers": helpers * 1e6, "timer": timer * 1e6, "waited": waited}

    def counted(stages, card=0.0):
        return lengths({**dict.fromkeys(("thread", "wall", "process", "outside", "behind", "cards", "sent"), 0), "card": card, "stages": stages}, 4)["chain"] / 1e6

    check("a chain of 3 ms of work while others do 5 and 8 that nobody waits for, ms", counted([stage(3, busiest=5, helpers=8)]), 3, 0)
    check("a chain of 1 ms, then 2 beside a helper of 3, ms", counted([stage(1, 1, after=2, busiest=3, helpers=3)]), 4, 0)
    check("a chain of 1 ms, then 5 beside a helper of 3, ms", counted([stage(1, 1, after=5, busiest=3, helpers=3)]), 6, 0)
    check("a chain of 1 ms, then 2 beside helpers of 3 that do 30 together, ms", counted([stage(1, 1, after=2, busiest=3, helpers=30)]), 9, 0)
    check("a chain of 1 ms, then a timer of 4 while a helper does 9, ms", counted([stage(1, 1, after=2, busiest=9, helpers=9, timer=4)]), 5, 0)
    check("a chain of 3, 1.5 and 4 ms and 7 on the card, ms", counted([stage(3), stage(0, 1, busiest=1, helpers=6), stage(0, 1, timer=4)], 7e6), 15.5, 0)
    plain = tell(Run(made_up()), quiet)
    check("a made-up run of 0.08: the ratio", plain["ratio"], 0.08, 0.001)
    check("a made-up run of 0.08: Rust's length, ms", plain["length_rust"][0] / 1e6, 1.0, 0.005)
    check("a made-up run of 0.08: private memory beside Rust", plain["memory"]["private"][0], 0.8, 0.0001)
    high = tell(Run(made_up(at=95, tail=(1.0, 3.0))), quiet)
    check("the ratio at the 95th percentile when a tenth of Blood's rounds takes three times as long", high["ratio"], 0.24, 0.006)
    check("Blood's length at the 95th percentile then, ms", high["length_blood"][0] / 1e6, 0.24, 0.006)

    card = tell(Run(made_up(clock="card", ratio=0.5)), quiet)
    check("a made-up run of 0.5 by the card's clock: the ratio", card["ratio"], 0.5, 0.005)

    def ends(what, wanted, **changes):
        """`wanted` is the one fault that the run has, or nothing."""
        told = tell(Run(made_up(**changes)), quiet)
        check(f"a made-up run with {what}: {wanted or 'no fault'}", float(told["code"] == (FOR_NOTHING if wanted else COUNTS) and len(told["faults"]) == bool(wanted) and wanted in "".join(told["faults"])), 1, 0)

    ends("nothing wrong", "")
    ends("a control of 1.05", "the control is not 1", control=1.05)
    ends("Blood as the control", "the control is not the Rust program", programs={"control": "b"})
    ends("half of the added work", "added to blood is not read back", added=0.5)
    ends("a clock that is a hundredth off", "the clocks go at rates", rates=1.01)
    ends("a thread that ran longer than the time", "times as long as the time", past=1.1)
    ends("other answers in one round of Blood", "the answers differ", answers=lambda side, pair, place: "b" if side == "blood" and (pair, place) == (3, 7) else "a")
    ends("no answers", "nobody gave an answer", answers=lambda *_: None)
    ends("no end", "the run was broken off", ended=None)
    ends("no answers of Blood", "the answers differ", answers=lambda side, *_: None if side.startswith("blood") else "a")
    ends("one answer to every input", "the input does nothing", walk=True)
    ends("an answer to each input", "", walk=True, answers=lambda side, pair, place: str(pair))
    late = {"behind": lambda side, pair, place: 0 if side.startswith("blood") else (place + len(side) + (0 if pair == "first" else pair)) % 3 * 24}
    late["answers"] = lambda side, pair, place: "old" if late["behind"](side, pair, place) else "a"
    ends("Rust an hour behind now and then, and its exact pictures known", "", settled="a", **late)
    ends("Rust behind, and nobody knows the exact pictures", "could not be compared", **late)
    ends("Rust behind, and Blood's pictures are others than the exact ones", "the answers differ", settled="c", **late)
    ends("Blood behind once", "Blood showed another hour", settled="a", behind=lambda side, pair, place: int(side == "blood" and (pair, place) == (3, 7)))
    ends("Blood behind in the very first round", "Blood showed another hour", settled="a", behind=lambda side, pair, place: int(side == "blood" and (pair, place) == ("first", 0)))
    ends("another answer in Blood's very first round", "the answers differ", answers=lambda side, pair, place: "b" if side == "blood" and (pair, place) == ("first", 0) else "a")
    ends("a control of 1.04", "the control is not 1", control=1.04)
    share = tell(Run(made_up(settled="a", **late)), quiet)["exact_rust"]
    check("the share of Rust's exact rounds then", share, 1 / 3, 0.02)
    prove_rows(check)


def prove_rows(check):
    """Each condition of a row fails or stays open by itself in one made-up run, and in no other."""
    ordinary, drag, still = (row_named(name) for name in ("dashboard_page_switch_cold", "map_drag_cold_p50", "map_pan_warm_p50"))
    spain, tighter = ordinary["recordings"]

    def row_run(row, share_of_baseline, **changes):
        return made_up(**{"row": row["name"], "operation": row["number"], "recording": spain, "clock": "chain", "at": row.get("at", 0), "rust_ms": row["baseline_ms"] * share_of_baseline, "past": 0.9} | changes)

    def found(what, wanted, row, share_of_baseline, holds, **changes):
        """`wanted` are the conditions that do not hold, and `holds` what is said of them."""
        told = tell(Run(row_run(row, share_of_baseline, **changes)), quiet)
        others = {name: held for name, (held, _) in told.get("conditions", {"the run counts for nothing": (False, "")}).items() if held is not True}
        check(f"{row['name']}, {what}: {'open is' if holds is None else 'not met is'} {', '.join(sorted(wanted)) or 'nothing'}", float(others == dict.fromkeys(wanted, holds)), 1, 0)
        check(f"{row['name']}, {what}: how it ends", told["code"], COUNTS if not wanted else FOR_NOTHING if holds is None else NOT_MET, 0)

    def fails(what, wanted, row, share_of_baseline, **changes):
        found(what, wanted, row, share_of_baseline, False, **changes)

    def stays_open(what, wanted, row, share_of_baseline, **changes):
        found(what, wanted, row, share_of_baseline, None, **changes)

    def in_rounds(ms, waited, *where):
        return lambda side, pair, place, start: (ms, waited) if side == "blood" and ("all" in where or (pair, place) in where) else (0, 0)

    fails("a run that is right", set(), ordinary, 0.8)
    check(f"{ordinary['name']}, a control of 1.05: how it ends", tell(Run(row_run(ordinary, 0.8, control=1.05)), quiet)["code"], FOR_NOTHING, 0)
    check(f"{ordinary['name']}, no picture in one round: how it ends", tell(Run(row_run(ordinary, 0.8, answers=lambda side, pair, place: None if (pair, place) == (2, 2) else "a")), quiet)["code"], FOR_NOTHING, 0)
    fails("Rust ten times slower than its baseline", {"a tenth of the baseline"}, ordinary, 10, ratio=0.0865)
    fails("a seventh of Rust", {"a tenth of Rust"}, ordinary, 0.5, ratio=0.15)
    fails("0.099 of Rust, give or take", {"a tenth of Rust"}, ordinary, 0.5, ratio=0.098, starts_scatter=0.06)
    fails("0.098 of the baseline, give or take", {"a tenth of the baseline"}, ordinary, 1.3, ratio=0.0754, starts_scatter=0.06)
    first, slowest = "the first round after the start", "the slowest round"
    fails("one round in the middle that is slower than all of Rust's", {slowest}, ordinary, 0.8, ratio=0.05, spikes={"blood": ((2, 5), 25)})
    fails("a first round slower than Rust's", {first}, ordinary, 0.8, ratio=0.05, first={"blood": 25}, spikes={"rust": ((3, 3), 3)})
    fails("a first round slower than all of Rust's", {first, slowest}, ordinary, 0.8, first={"blood": 100})
    fails("a slow round in the first turn, but not the first", {slowest}, ordinary, 0.8, ratio=0.05, spikes={"blood": (("first", 4), 25)})
    fails("a first round of the first pair slower than Rust's", {slowest}, ordinary, 0.8, ratio=0.05, spikes={"blood": ((0, 0), 25)})
    fails("three times Rust's memory", {"memory beside Rust"}, ordinary, 0.8, memory=(100, 300))
    fails("a third of Rust's memory", set(), ordinary, 0.8, memory=(300, 100))
    fails("more only while it works", {"memory beside Rust"}, ordinary, 0.8, memory=(100, 100), peak=(110, 300))
    fails("more memory of the card", {"memory beside Rust"}, ordinary, 0.8, card=(100, 120))
    fails("less memory than Rust now, more than the baseline", {"memory of the baseline"}, ordinary, 0.8, memory=(1000, 900))
    opening = row_named("map_load_cold")
    fails("less at most than Rust, more than the baseline", {"memory of the baseline"}, opening, 0.8, memory=(700, 600), peak=(3000, 2900))
    fails("as much at most as the baseline", set(), opening, 0.8, memory=(700, 600), peak=(2500, 2400))
    threads = "processor time of all threads"
    fails("helpers that do more than all of Rust's threads", {threads}, ordinary, 0.8, others=(1, 14))
    fails("helpers that do less than all of Rust's threads", set(), ordinary, 0.8, others=(1, 11))
    fails("work behind the clock, more than all of Rust's", {threads}, ordinary, 0.8, outside=(0.0, 45.0))
    fails("as much work behind the clock as Rust", set(), ordinary, 0.8, outside=(45.0, 45.0))
    waits, card, own, cores = "no wait untold", "the card's time of every picture", "the row's own operation and recording", "held to four cores"
    stays_open("20 ms that nobody explains", {waits}, ordinary, 0.8, untold_ms=in_rounds(20, 0, "all"))
    stays_open("20 ms that nobody explains in one round of a start", {waits}, ordinary, 0.8, untold_ms=in_rounds(20, 0, (4, 6)))
    stays_open("20 ms that nobody explains in the very first round", {waits}, ordinary, 0.8, untold_ms=in_rounds(20, 0, ("first", 0)))
    stays_open("20 ms in a wait that nobody explains", {waits}, ordinary, 0.8, untold_ms=in_rounds(20, 1, (4, 6)))
    stays_open("a quarter more than the thread's own work", {waits}, ordinary, 0.8, untold_ms=in_rounds(1.0, 0, "all"))
    stays_open("20 ms that nobody explains, in a picture that takes the card 2", {waits}, ordinary, 0.8, card_ms=(2, 2), untold_ms=in_rounds(20, 0, "all"))
    fails("a wait of 2 ms for a card that takes 2", set(), ordinary, 0.8, card_ms=(2, 2), untold_ms=in_rounds(2, 1, "all"))
    fails("0.15 ms that nobody explains", set(), ordinary, 0.8, untold_ms=in_rounds(0.15, 1, "all"))
    fails("20 ms in every round, each time in all starts but one", set(), ordinary, 0.8, untold_ms=lambda side, pair, place, start: (20 * (start != place), 0))
    stays_open("Blood says nothing of the card", {card}, ordinary, 0.8, sends=(1, None), cards=(1, 0))
    stays_open("Rust says nothing of the card", {card}, ordinary, 0.8, sends=(None, 1), cards=(0, 1))
    stays_open("the time of one half of the picture is missing", {card}, ordinary, 0.8, sends=(1, 2))
    fails("nothing had to be drawn anew", set(), ordinary, 0.8, sends=(1, 0), cards=(1, 0))
    stays_open("90 rounds", {"enough rounds"}, ordinary, 0.8, starts=5, pairs=1, count=9)
    fails("100 rounds", set(), ordinary, 0.8, starts=5, pairs=1)
    stays_open("another operation", {own}, ordinary, 0.8, operation=2011)
    stays_open("another recording", {own}, ordinary, 0.8, recording="fixture")
    stays_open("no recording", {own}, ordinary, 0.8, recording=None)
    miss = tell(Run(row_run(ordinary, 0.8, ratio=0.3, recording="fixture")), quiet)
    check("a miss on another recording: how it ends", miss["code"], FOR_NOTHING, 0)
    check("a miss on another recording: that it is named", float(miss["conditions"]["a tenth of Rust"][0] is False), 1, 0)
    fails("Spain in its other form", set(), ordinary, 0.8, recording=tighter)
    stays_open("all cores", {cores}, ordinary, 0.8, cores=0)
    stays_open("Blood alone on more cores", {cores}, ordinary, 0.8, given={"blood": 16})
    fails("half of Rust and below 4 ms", set(), drag, 3, ratio=0.5)
    fails("3.95 ms, give or take", {"the goal", "the goal in the first turn after the start"}, drag, 3, ratio=0.633, starts_scatter=0.06)
    fails("a control of 1.05, where the ratio is not judged", set(), drag, 3, ratio=0.5, control=1.05)
    fails("9 ms in every tenth frame", {"the goal", "the goal in the first turn after the start"}, drag, 3, ratio=0.3, tail=(1.0, 5.0))
    fails("9 ms in the very first frame alone", {"the goal in the first turn after the start"}, drag, 3, ratio=0.3, first={"blood": 5})
    fails("ten times the old baseline, which stood still", set(), still, 100, ratio=0.09)
    fails("a fifth of Rust", {"a tenth of Rust"}, still, 1, ratio=0.2)
    times = [{"began": f"2026-01-01 1{at}:00:00", "ended": f"2026-01-01 1{at}:10:00"} for at in range(5)]
    good = [row_run(ordinary, 0.8, emptied=at == 1, **time) for at, time in enumerate(times[:3])]

    def judged(what, wanted, files, says=""):
        said = []
        code = pace_judge.judge(files, said.append)
        check(f"{what}: how the row is judged{', and that it says ' + repr(says) if says else ''}", code if says in " ".join(said) else -1, wanted, 0)

    def on_a_free_machine(passed_ms, row=drag, at=0, busy=0.001, first_ms=None, untold=None, behind=0, answer="a", ended=True, rounds=10, starts=4, emptied=None, **note):
        """`passed_ms` in every round, `first_ms` in the first of a start, `untold` places of a turn that take 20 ms more than they
        account for, in the starts that it names."""
        lines = [{"kind": "free", "form": FORM, "row": row["name"], "operation": row["number"], "input": 0, "walk": False, "program": "b", "recordings": {"blood": spain}, "cores": CORES, "threads": 1,
                  "emptied": at == 1 if emptied is None else emptied, "began": times[at]["began"]} | note]
        for start in range(starts):
            lines.append({"start": start, "resting": busy, "given": lines[0]["cores"] * lines[0]["threads"]})
            for pair, marked in itertools.product(range(3), (0, 1)):
                more = [20e3 * bool(marked and untold and (pair, place) in untold[0] and start in untold[1]) for place in range(rounds)]
                lengths_ms = [first_ms if first_ms and not pair and not marked and not place else passed_ms for place in range(rounds)]
                lines.append({"start": start, "at": 0, "marked": marked, "first": not pair and not marked, "answers": [answer] * rounds,
                              "rounds": [{"wall": ms * 1e6, "card": 0.0, "behind": behind * ((pair, place, start) == (1, 7, 2)), "stages": [[1e3 * ms + over, 1e3 * ms, 1e3 * ms, 0]]} for place, (ms, over) in enumerate(zip(lengths_ms, more, strict=True))]})
        return [*lines, *([{"ended": times[at]["ended"]}] if ended else [])]

    def free(passed_ms, **more):
        return [on_a_free_machine(passed_ms, **{"at": at} | more) for at in range(3)]

    judged("three right runs, one with the cache emptied", COUNTS, good, "dashboard_page_switch_cold: MET; 3 of 3 pair runs count")
    judged("two runs", FOR_NOTHING, good[:2], "2 runs at different times")
    with contextlib.suppress(Failed):
        pace_judge.judge([[good[0][0] | {"form": 2}, *good[0][1:]], *good[1:]], quiet)
        check("a run of another version of pace.py is refused", 0, 1, 0)
    judged("three runs, the cache never emptied", FOR_NOTHING, [good[0], good[2], row_run(ordinary, 0.8, **times[3])], "no run with the cache emptied")
    judged("three runs, two at the same time", FOR_NOTHING, [good[0], good[1], row_run(ordinary, 0.8, **times[0])], "2 runs at different times")
    judged("a fourth run that is worse", NOT_MET, [*good, row_run(ordinary, 0.5, ratio=0.15, **times[3])], "a tenth of Rust fails in 1 of 4 runs")
    judged("a fourth run that was broken off", FOR_NOTHING, [*good, row_run(ordinary, 0.8, **times[3] | {"ended": None})], "the run was broken off")
    both = []
    pace_judge.judge([*good, *drags_of(row_run, drag, times)], both.append)
    check("two rows judged together: that each is named", sum(line.startswith(f"{row['name']}: ") for line in both for row in (ordinary, drag)), 2, 0)
    judged("a run of another program", FOR_NOTHING, [*good[:2], row_run(ordinary, 0.8, programs={"blood": "c"}, **times[2])], "not of the same programs")
    judged("a run on Spain's other form", FOR_NOTHING, [*good[:2], row_run(ordinary, 0.8, recording=tighter, **times[2])], "not of the same operation, input and recording")
    judged("a run of another input", FOR_NOTHING, [*good[:2], row_run(ordinary, 0.8, asked=3, **times[2])], "not of the same operation, input and recording")
    judged("three runs of a stand-in", FOR_NOTHING, [row_run(ordinary, 0.8, operation=2011, emptied=at == 1, **times[at]) for at in range(3)], "operation 2011, the row's is 3")
    waits = [*good[:2], row_run(ordinary, 0.8, untold_ms=in_rounds(200, 0, (4, 6)), **times[2])]
    judged("a wait that nobody explains", FOR_NOTHING, waits, "no wait untold")
    judged("a wait that nobody explains and that a free machine does not show", COUNTS, [*waits, on_a_free_machine(3.2, ordinary)])
    judged("a wait that nobody explains, on a free machine too", FOR_NOTHING, [*waits, on_a_free_machine(3.2, ordinary, untold=({(1, 3)}, range(4)))], "in 1 of the 30 rounds of a start")
    judged("a miss in a run with a wait that nobody explains", FOR_NOTHING, [row_run(ordinary, 0.8, ratio=0.3, untold_ms=in_rounds(200, 0, (4, 6)), emptied=at == 1, **times[at]) for at in range(3)], "a tenth of Rust fails where another stays open in 3 of 3 runs")
    judged("a miss in runs whose waits a free machine explains", NOT_MET, [*(row_run(ordinary, 0.8, ratio=0.3, untold_ms=in_rounds(200, 0, (4, 6)), emptied=at == 1, **times[at]) for at in range(3)), on_a_free_machine(3.2, ordinary)], "a tenth of Rust fails in 3 of 3 runs")
    judged("a stand-in that misses the goal", FOR_NOTHING, [*(row_run(drag, 3, ratio=5, card_ms=(0.5, 0.5), operation=2011, emptied=at == 1, **times[at]) for at in range(3)), *free(30, operation=2011)], "the goal fails where another stays open in 3 of 3 runs")
    judged("one run that misses, another recording in the others", NOT_MET, [row_run(ordinary, 0.8, ratio=0.3, **times[0]), *(row_run(ordinary, 0.8, recording="fixture", **times[at]) for at in (1, 2))], "a tenth of Rust fails in 1 of 3 runs")
    judged("a free machine that is held up in one start", COUNTS, [*waits, on_a_free_machine(3.2, ordinary, untold=({(1, 3)}, [2]))])
    judged("a wait that only a free machine shows", FOR_NOTHING, [*good, on_a_free_machine(3.2, ordinary, untold=({(0, 0)}, range(4)))], "in 1 of the 30 rounds of a start")
    drags = drags_of(row_run, drag, times)
    judged("a goal in milliseconds without a free machine", FOR_NOTHING, drags, "0 runs at different times on a free machine")
    judged("a goal in milliseconds, 3.2 ms pass on a free machine and 0.5 on the card", COUNTS, [*drags, *free(3.2)], "map_drag_cold_p50: MET; 3 of 3 pair runs count, 3 of 3 on a free machine")
    judged("a goal in milliseconds, 3.8 ms pass on a free machine and 0.5 on the card", NOT_MET, [*drags, *free(3.8)], "together 4.300 ms")
    judged("a goal in milliseconds, one frame in ten of 3.8 ms", NOT_MET, [*drags, *free(3.2)[:2], tenth_slower(on_a_free_machine(3.2, at=2), 3.8)], "together 4.300 ms")
    judged("a goal in milliseconds, the first frame of a start on a free machine takes 5 ms", NOT_MET, [*drags, *free(3.2, first_ms=5)], "in the first turn after the start")
    judged("a goal in milliseconds, two runs on a free machine", FOR_NOTHING, [*drags, *free(3.2)[:2]], "2 runs at different times on a free machine")
    judged("a goal in milliseconds, three runs on a free machine at once", FOR_NOTHING, [*drags, *(on_a_free_machine(3.2, emptied=True) for _ in range(3))], "1 runs at different times on a free machine")
    judged("a goal in milliseconds, the cache never emptied on a free machine", FOR_NOTHING, [*drags, *free(3.2, emptied=False)], "no run with the cache emptied on a free machine")
    judged("a goal in milliseconds, others work on the free machine", FOR_NOTHING, [*drags, *free(3.2, busy=0.2)], "the machine was busy for 20.0%")
    judged("a goal in milliseconds, eight whole cores", FOR_NOTHING, [*drags, *free(3.2, cores=8)], "8 cores of 1 threads each asked for, 8 threads given")
    judged("a goal in milliseconds, one round a turn", FOR_NOTHING, [*drags, *free(3.2, rounds=1)], "12 rounds in 4 starts are too few")
    judged("a goal in milliseconds, one start", FOR_NOTHING, [*drags, *free(3.2, starts=1, rounds=50)], "150 rounds in 1 starts are too few")
    judged("a goal in milliseconds, no picture on the free machine", FOR_NOTHING, [*drags, *free(3.2, answer=None)], "240 of 240 rounds showed no picture")
    judged("a goal in milliseconds, one answer to every input", FOR_NOTHING, [*drags, *free(3.2, walk=True)], "the input does nothing")
    judged("a goal in milliseconds, a free run that was broken off", FOR_NOTHING, [*drags, *free(3.2, ended=False)], "it was broken off")
    judged("a goal in milliseconds, a stand-in on the free machine", FOR_NOTHING, [*drags, *free(3.2, operation=2011)], "operation 2011, the row's is 41")
    judged("a goal in milliseconds, another recording on the free machine", FOR_NOTHING, [*drags, *free(3.2, recordings={"blood": "fixture"})], "another recording")
    judged("a goal in milliseconds, another program on the free machine", FOR_NOTHING, [*drags, *free(3.2, program="c")], "not of the same programs")
    judged("a goal in milliseconds, another hour once on the free machine", NOT_MET, [*drags, *free(3.2, behind=24)], "another hour")


def drags_of(row_run, drag, times):
    return [row_run(drag, 3, ratio=0.5, card_ms=(0.5, 0.5), emptied=at == 1, **time) for at, time in enumerate(times[:3])]


def tenth_slower(lines, ms):
    for line in lines:
        if "rounds" in line and not line["first"]:
            line["rounds"][5]["wall"] = ms * 1e6
    return lines


class MadeUp(Program):
    """`pace_prove.py LENGTH_MS [WORD ..]`: a program that answers turns without working, and that is none: nothing is started. One
    nanosecond is one cycle. An emptied cache makes a round twice as long, every other round has a stage more, the second stage is a
    wait. WORDs: a `late` program shows the hour before in every third round unless it may take its time, a `never` one always,
    a `slow` one takes a hundred times as long in its very first round, a `blind` one shows no picture, a `cardless` one doesn't say how long the
    card took, the `same` one answers alike in every round of a turn, one that `waits` does so for
    20 ms in the last round of a turn and tells nobody."""

    def start(self, words, threads):
        self.length_ms, self.words, self.fresh, self.processors_given = float(words[1]), words[2:], True, threads or 16
        self.rng, self.lines = random.Random(self.name), deque([f"pace 3 1000000000 10000000 1.0 {self.processors_given} 1000"])

    def line(self):
        return self.lines.popleft()

    def end(self):
        pass

    def say(self, line):
        words = line.split()
        if words[0] == "probe":
            self.lines.append("probe 100 10100")
            return
        operation, at, warm, count = map(int, words[1:5])
        extra, flags, after = float(words[5]), int(words[6]), int(words[7])
        for place in range(warm, warm + count):
            length = 200 if words[0] == "known" else self.length_ms * 1e6 * self.rng.gauss(1, 0.002) * (2 if flags & EMPTY_CACHE else 1)
            if words[0] == "turn":
                length, self.fresh = length * (100 if self.fresh and "slow" in self.words else 1), False
            behind = int("never" in self.words or "late" in self.words and place % 3 == 0 and not flags & SETTLED)
            stages = [length / 2] * 2 if place % 2 else [length / 4, length / 2, length / 4]
            unsaid = 20e6 * ("waits" in self.words and place == warm + count - 1)
            told = [f"{(stage + unsaid * (at == 0)) / 100:.0f}:{0 if at == 1 else stage:.0f}:0:{stage * (at == 1):.0f}:{stage * (at == 1):.0f}:0:{int(at == 1)}" for at, stage in enumerate((*stages, extra))] if flags & COUNT_STAGES else []
            cards, answer = int("cardless" not in self.words), "-" if "blind" in self.words else f"{operation:04x}{at + place * ('same' not in self.words) - behind:012x}"
            self.lines.append(" ".join([f"sample {length + extra - stages[1]:.0f} {(length + extra) / 100:.0f} {length + extra:.0f} {after * 1000} {length / 10:.1f} {cards} 1 {answer} {behind}", *told]))
        self.lines.append(" ".join(["done", *[str(80 << 20)] * 5]))


def prove_commands(check):
    """`run`, `chain` and `judge` as they are called, on made-up programs."""
    import pace
    clock, ticks = itertools.count(), itertools.count()
    pace.REST_S = 0.0
    pace.now = lambda: f"2026-01-01 10:{next(clock):05}"
    pace.threads_a_core = lambda: 2
    pace.machine_ticks = lambda: (next(ticks),) * 2
    spain = next(iter(row_named("map_drag_cold_p50")["recordings"]))
    pace.digest_of = lambda path: spain

    def made_up_program(*words):
        return f'"{Path(__file__).resolve().as_posix()}" {" ".join(map(str, words))}'

    def call(*words):
        with contextlib.redirect_stdout(io.StringIO()) as said, contextlib.redirect_stderr(io.StringIO()):
            code = pace.main([str(word) for word in words], MadeUp)
        told = said.getvalue()
        return code, told, json.loads(told.rsplit("json ", 1)[1]) if "json " in told else {}

    with tempfile.TemporaryDirectory() as folder:
        recording = Path(folder) / "made up.battleplan"
        recording.write_bytes(b"")

        def program(*words):
            return f'{made_up_program(*words)} "{recording.as_posix()}"'

        def paired(out, rust, blood, *more, row="map_drag_cold_p50"):
            return call("run", "--row", row, "--rust", rust, "--blood", blood, "--walk", "--starts", 5, "--pairs", 4, "--count", 4, "--out", Path(folder) / out, *more)

        def kept(name):
            return [json.loads(line) for line in (Path(folder) / name).read_text(encoding="utf-8").splitlines()]

        rust, blood = program(6, "late"), program(1.5)
        ends = [paired("first", rust, blood), paired("emptied", rust, blood, "--empty-cache"), paired("last", rust, blood)]
        check("made-up programs, three runs: how they end", sum(code for code, *_ in ends), 0, 0)
        check("made-up programs: Blood's length with a tenth of it on the card, ms", ends[0][2]["length_blood"][0] / 1e6, 1.65, 0.02)
        check("made-up programs: Blood's length with the cache emptied, ms", ends[1][2]["length_blood"][0] / 1e6, 3.3, 0.04)
        check("made-up programs, a cold row: Rust's share of exact rounds, the first of each turn among them", ends[0][2]["exact_rust"], 0.5, 0)
        check("made-up programs: what of Blood's chain others did in a wait", Run(kept("first")).by_helpers("blood"), 0.5 / 1.1, 0.01)
        check("made-up programs: processors that each was given", max(abs(count - 8) for line in kept("first") if "given" in line for count in line["given"].values()), 0, 0)
        rounds = [one for line in kept("first") if "pair" in line for side in line["sides"].values() for one in side["rounds"]]
        check("made-up programs: milliseconds behind a turn that they were told to count", max(one["outside"] for one in rounds) / 1000, 50, 0)
        check("a made-up program that never shows the exact picture: how it ends", paired("never", program(6, "never"), blood)[0], 1, 0)
        check("a made-up run without added work: how it ends", paired("bare", rust, blood, "--no-added")[0], FOR_NOTHING, 0)
        check("a made-up Blood that is late: how it ends", paired("late", rust, program(1.5, "late"))[0], FOR_NOTHING, 0)
        check("a made-up Blood that does not say how long the card took: how it ends", paired("cardless", rust, program(1.5, "cardless"))[0], FOR_NOTHING, 0)
        slow = paired("slow", program(50), program(4, "slow"), row="dashboard_page_switch_cold")
        check("a made-up Blood whose very first round is slow: conditions that fail", float([name for name, (holds, _) in slow[2]["conditions"].items() if holds is False] == ["the first round after the start", "the slowest round"]), 1, 0)
        check("a made-up Blood whose very first round is slow, in a row with a goal: conditions that fail",
              float([name for name, (holds, _) in paired("slow too", rust, program(1.5, "slow"))[2]["conditions"].items() if holds is False] == ["the goal in the first turn after the start"]), 1, 0)
        few = call("run", "--row", "recording_first_open", "--rust", program(50, "same"), "--blood", program(5, "same"), "--rust-count", 1, "--starts", 5, "--pairs", 1, "--count", 10, "--out", Path(folder) / "few")
        check("a made-up Rust that does one round where Blood does ten: how it ends", few[0], COUNTS, 0)
        check("a made-up Rust that does one round where Blood does ten: rounds of both in a start", sum(len(one["rounds"]) for line in kept("few")[1:3] for turns in (line.get("first", {}), line.get("sides", {})) for one in turns.values()), 12 + 24, 0)
        check("a made-up Rust that does fewer rounds of a row that is judged by them: how it ends", paired("fewer", rust, blood, "--rust-count", 1)[0], 1, 0)
        warm = paired("warm", program(50, "late"), program(4), row="dashboard_page_switch_warm")
        check("a made-up run of a warm row: rounds of the first turn, the one that warms up among them", len(Run(kept("warm")).starts[0]["first"]["blood"]["rounds"]), 5, 0)
        check("a made-up run of a warm row: how the answers come out where Rust is late in the first turn", sum(Run(kept("warm")).answers()[:3]) + warm[2]["counts"], 1, 0)
        for first, more in (("three", ("--row", "map_drag_cold_p50")), ("two", ("--operation", 3))):
            code, told, _ = call("chain", *more, "--program", blood, "--wall", "--starts", 1, "--pairs", 4, "--count", 5, "--out", Path(folder) / "other")
            check(f"a chain whose rounds have two stages or three, {first} at first: how it ends", code, 0, 0)
            check(f"a chain whose rounds have two stages or three, {first} at first: rounds with a third", float("in 8 of 20 rounds" in told or "in 12 of 20 rounds" in told), 1, 0)
        code, told, _ = call("chain", "--operation", 3, "--program", program(1.5, "waits"), "--starts", 3, "--pairs", 4, "--count", 5)
        check("a chain with 20 ms in one round of a turn that nothing accounts for: that it says so", float("passes in 4 of the 21 rounds" in told), 1, 0)
        names = ["first", "emptied", "last"]

        def alone(name, command, *more):
            call("chain", "--row", "map_drag_cold_p50", "--program", command, "--wall", "--walk", "--starts", 3, "--pairs", 8, "--count", 5, "--out", Path(folder) / name, *more)
            return name

        def judged(what, wanted, *free):
            check(f"made-up programs, {what}: how they are judged", call("judge", *(Path(folder) / name for name in (*names, *free)))[0], wanted, 0)

        plain = [alone("free", blood), alone("free emptied", blood, "--empty-cache"), alone("free last", blood)]
        lines = kept("free")
        rounds = [one for line in lines if "rounds" in line for one in line["rounds"]]
        check("a chain with a tenth of it on the card, ms", median([one["chain"] for one in rounds if "chain" in one]) / 1e6, 1.65, 0.02)
        check("what passed on a free machine, ms", median([one["wall"] for line in lines if "rounds" in line and not line["marked"] for one in line["rounds"]]) / 1e6, 1.5, 0.02)
        check("rounds on a free machine, the first turns and what the program does alone", len(rounds), 3 * 8 * 5 * 2, 0)
        judged("by all their runs", COUNTS, *plain)
        judged("without the free machine", FOR_NOTHING)
        judged("on a free machine where the very first round is slow", NOT_MET, *(alone(f"slow {at}", program(1.5, "slow"), *["--empty-cache"][at:]) for at in range(2)), alone("slow 2", program(1.5, "slow")))
        judged("on a free machine without a picture", FOR_NOTHING, *(alone(f"blind {at}", program(1.5, "blind"), *["--empty-cache"][at:]) for at in range(2)), alone("blind 2", program(1.5, "blind")))
        judged("on sixteen cores of a free machine", FOR_NOTHING, *(alone(f"many {at}", blood, "--cores", 16, *["--empty-cache"][at:]) for at in range(2)), alone("many 2", blood, "--cores", 16))
        pace.threads_a_core = lambda: 1
        judged("on eight whole cores that somebody took for four", FOR_NOTHING, *(alone(f"whole {at}", blood, "--threads", 2, *["--empty-cache"][at:]) for at in range(2)), alone("whole 2", blood, "--threads", 2))
        judged("on four whole cores", COUNTS, *(alone(f"right {at}", blood, *["--empty-cache"][at:]) for at in range(2)), alone("right 2", blood))
        pace.threads_a_core = lambda: 2
        check("a made-up program for sixteen cores: processors that it was given", max(line["given"] for line in kept("many 2") if "given" in line), 32, 0)


def prove_clocks(check, program, with_card):
    def least(rounds, clock="thread"):
        return min(one[clock] for one in rounds)

    def known(kind, warm=1, count=60, **more):
        rounds, memory = program.turn(kind, 0, warm, count, what="known", **more)
        return [lengths(one, CORES) for one in rounds], memory

    check("processors it was given", program.processors, 2 * CORES, 0)
    said, _ = program.turn(1004, 0, 1, 5, marks=1)
    check("what a program says: stages, answer, hours behind, card", sum((len(one["stages"]), one["answer"], one["behind"], one["card"]) == (3, SAID, (at + 1) % 3, 6000.0) for at, one in enumerate(said)), 5, 0)
    check("what a program says: two sends and the card's time for both", sum((one["sent"], one["cards"]) == (2, 2) for one in said), 5, 0)
    check("what a program says: waits in the second stage and the third", sum([stage["waited"] for stage in one["stages"]] == [0, 1, 1] for one in said), 5, 0)
    check("what a program says: a timer of 3 ms in the second stage and in no other", sum([stage["timer"] for stage in one["stages"]] == [0, 3e6, 0] for one in said), 5, 0)
    check("a stage with nothing in it behind a mark, us", median([one["stages"][-1]["before"] + one["stages"][-1]["after"] for one in said]) / 1000, 1.0, 1.0)
    said, _ = program.turn(1004, 0, 1, 5, settled=True)
    check("hours behind when every picture has to be the exact one", sum(one["behind"] != 0 for one in said), 0, 0)
    nothing, _ = program.probe()
    check("two readings of the clock, us", nothing / 1000, 0.5, 0.5)
    empty, _ = known(NOTHING, marks=1)
    check("an empty round by the chain, us", middle([one["chain"] for one in empty]) / 1000, 1.0, 1.0)
    one, _ = known(ONE, count=200)
    unit = least(one)
    print(f"  one unit is {shown(unit)}")
    check("rounds that come back", len(one), 200, 0)
    check("time that passed / time the thread ran, at best", min(each["wall"] / each["thread"] for each in one), 1.0, 0.02)
    check("all threads / the own one when only that works", least(one, "process") / unit, 1.0, 0.02)
    two, _ = known(TWO, count=100)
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
    side, _ = known(CHAIN, count=100, marks=1)
    check("stages between the marks", len(side[0]["stages"]), 3, 0)
    check("all threads of a round with marks, units", min(sum(stage[2] for stage in each["stages"]) for each in side) * 1000 / unit, 5.0, 0.25)
    on_one = [lengths(each, 1) for each in program.turn(CHAIN, 0, 1, 100, what="known", marks=1)[0]]
    check("one unit, two side by side on one core, 3 ms of a timer: ms", least(on_one, "chain") / 1e6, 5 * unit / 1e6 + 3, 0.15 * unit / 1e6)
    check("one unit, two side by side, 3 ms of a timer: ms", least(side, "chain") / 1e6, 3 * unit / 1e6 + 3, 0.1 * unit / 1e6)
    longer, _ = known(CHAIN, count=100, extra_ns=1_000_000, marks=1)
    check("1 ms added to a chain, ms", (least(longer, "chain") - least(side, "chain")) / 1e6, 1.0, 0.1)
    plain, _ = known(CHAIN)
    check("the own thread beside two helpers and a timer, units", least(plain) / unit, 1.0, 0.1)
    check("all threads without marks, units", least(plain, "process") / unit, 5.0, 0.25)
    short, _ = known(THREADS_END, count=40, marks=1)
    check("one unit, then threads of one, two and three that end: units", least(short, "chain") / unit, 4.0, 0.2)
    uneven, _ = known(UNEVEN_STAGES, count=10, marks=1)
    check("stages of rounds that take turns", sum(len(each["stages"]) for each in uneven), 25, 0)
    handed, _ = known(HANDS_OVER, marks=1)
    check("one unit handed to a helper and waited for, but not told of: the chain, units", least(handed, "chain") / unit, 0.0, 0.05)
    check("one unit handed to a helper: the own thread, units", least(handed) / unit, 0.0, 0.05)
    check("one unit handed to a helper and not told of: rounds in which time is untold", sum(bool(pace_judge.untold(each)) for each in handed), len(handed), 0)
    for kind, what, units, count in ((OTHERS_WORK_ON, "one unit while a helper does three that nobody waits for", 1, 40), (OTHERS_WORK_ASIDE, "one unit and a wait for another, while a helper does three aside", 2, 40),
                                     (SIDE_BY_SIDE, "one unit beside a helper's two, and it says so", 2, 40), (HANDED_UNSAID, "one unit beside a helper's two, and it does not say so", 3, 40),
                                     (HANDED_TWICE, "one unit between handing over one and handing over another", 2, 40), (WAITS_TWICE, "one unit and two waits for one each", 3, 40)):
        rounds = known(kind, count=count, marks=1)[0]
        check(f"{what}: units at best", least(rounds, "chain") / unit, units, 0.05 * units)
        check(f"{what}: units at the median", median([each["chain"] for each in rounds]) / unit, units, 0.15 * units)
        if kind == OTHERS_WORK_ON:
            check(f"{what}: the chain / the own thread, in the round where it is most", max(each["chain"] / each["thread"] for each in rounds), 1.0, 0.02)
    limited, _ = known(WAITS_SO_LONG, count=20, marks=1)
    check("one unit and a wait of 3 ms at most, while a helper does eight: ms at the median", median([each["chain"] for each in limited]) / 1e6, unit / 1e6 + 3, 0.15 * unit / 1e6)
    later, _ = known(WORKS_LATER, count=20)
    check("a helper's unit behind the clock, units inside", least(later, "process") / unit, 1.0, 0.05)
    check("a helper's unit behind the clock, units outside", median([one["outside"] for one in later]) / unit, 1.0, 0.1)
    last, _ = known(WORKS_LATER, count=1, after=50)
    check("a helper's unit behind the last round, units outside", last[0]["outside"] / unit, 1.0, 0.25)
    waits, _ = known(WAITS_UNTOLD, count=20, marks=1)
    check("3 ms that nobody told of: rounds in which time is untold", sum(bool(pace_judge.untold(each)) for each in waits), 20, 0)
    check("work without a wait: time that is untold at best, us", min(pace_judge.untold(each) for each in known(ONE, marks=1)[0]) / 1000, 0, 0)
    kept, emptied = [], []
    for _ in range(6):
        kept += known(READS_A_FIELD, count=4)[0]
        emptied += known(READS_A_FIELD, count=4, empty=True)[0]
    check("4 MiB read out of order once the cache is emptied, against before: at least twice", float(median([one["thread"] for one in emptied]) > 2 * least(kept)), 1, 0)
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
    for at in range(16):
        pair = {count: program.turn(1005, count, 3, 5) for count in ((layers, 2 * layers) if at % 2 else (2 * layers, layers))}
        ratios.append(math.fsum(one["card"] for one in pair[2 * layers][0]) / math.fsum(one["card"] for one in pair[layers][0]))
    check("twice the layers / once by the card's clock", middle(ratios), 2.0, 0.1)
    held = pair[layers][1]
    long, _ = program.turn(1005, 4 * layers, 3, 20)
    check("the card's time / the time that passed, at best", max(one["card"] / one["wall"] for one in long), 0.9, 0.12)
    _, kept = program.turn(1006, 256, 0, 1)
    check("256 MiB kept on the card, MiB", (kept["card"] - held["card"]) / 1048576, 256, 8)


def prove(command, with_card):
    faults, done = [], []

    def check(what, found, wanted, within):
        done.append(what)
        good = abs(found - wanted) <= within
        print(f"  {'ok  ' if good else 'FAIL'} {what}: {found:.3f}, expected {wanted:.3f} +- {within:.3f}")
        if not good:
            faults.append(what)

    prove_judging(check)
    prove_commands(check)
    if command:
        program = Program(command, 2 * CORES).ready()
        try:
            prove_clocks(check, program, with_card)
        finally:
            program.end()
    elif with_card:
        raise Failed("--card needs a program")
    print(f"  {len(done)} checks: the harness counts right" if not faults else f"  THE HARNESS IS WRONG in {len(faults)} of {len(done)} checks: " + "; ".join(faults))
    return FOR_NOTHING if faults else 0

