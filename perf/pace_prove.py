"""Shows that perf/pace.py counts and judges right: the judging on made-up runs whose answer is known, the commands on made-up
programs, the clocks of a real program on work whose size is known. The harness in the program does that work itself, so any
program that holds it can be tried.
"""
import argparse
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
from pace_judge import BY_THE_MEDIAN, CORES, COUNTS, FOR_NOTHING, FORM, GOAL, NOT_MET, Failed, Run, goal_ms, interval, mean, median, middle, quantile, row_named, shown, student, tell
from pace_program import COUNT_STAGES, EMPTY_CACHE, SETTLED, Program, lengths, orders

NOTHING, ONE, TWO, CHAIN, FIRST_IS_LONG, KEEPS, THREADS_END, TAKES_AND_GIVES, HANDS_OVER, WORKS_LATER, WAITS_UNTOLD, READS_A_FIELD, UNEVEN_STAGES, OTHERS_WORK_ON, OTHERS_WORK_ASIDE, SIDE_BY_SIDE, HANDED_UNSAID, HANDED_TWICE, WAITS_SO_LONG, WAITS_TWICE, OTHERS_MARK, LOCKED_OUT, WAITS_LOCKED_OUT, HELPS_THE_HELPER, WAITS_BETWEEN, LONG_WORK, CARD_COMES_AFTER, CARD_IS_AWAITED = range(28)
SAID = "f23b0fd46474a52f"
DRAG = "map_drag_cold_p50 beside"
"""A row with six inputs and a goal of the user's own, 4 ms: the drag right after an opening."""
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


def made_up(ratio=0.08, rust_ms=1.0, row=None, clock="thread", at=0, control=1.0, added=1.0, rates=1.0, past=0.5, answers=None, behind=None, settled=None, inputs=1,
            starts_scatter=0.0, tail=(1.0, 1.0), memory=(100.0, 80.0), peak=None, card=(0.0, 0.0), card_ms=(0.0, 0.0), sends=(1, 1), cards=(1, 1), others=(1.0, 1.0), outside=(0.0, 0.0), untold_ms=None,
            starts=20, pairs=6, count=10, cores=CORES, given=None, emptied=False, began="2026-01-01 10:00:00", ended="2026-01-01 10:10:00", programs=None, spikes=None, first=None, first_cards=None, first_card_ms=None, spikes_of=(), operation=0, asked=0, recording="r"):
    """The lines of a run made up of these. Pairs are (Rust, Blood). `answers` and `behind` are functions of side, pair and round,
    `untold_ms` one of side, pair, round and start: what passes in it beyond the chain, and whether that is in a wait that was told of.
    The pair of the first turn after the start is "first". `starts_scatter` is how far Blood's starts lie to both sides, `tail` how much
    longer one round in ten takes, `peak` what was held at most, in MiB like `memory` and `card`. `card_ms` is how much of a round the
    card takes, `sends` and `cards` how many sends and times of it a program tells of, `others` how much more all threads do than the
    chain says. `spikes` names for a side the one round of a start, by pair and place, that takes so many times as long, `first` how
    much longer the first round after the start takes, `first_cards` and `first_card_ms` what the program tells of the card in the first turn alone, `spikes_of`
    the starts in which Blood's first round takes a hundred times as long. `added` is the share of the work added to Blood that shows:
    a tenth of its length, in a row with a goal in milliseconds at least a tenth of that."""
    least_added = 0.1 * row_named(row).get("goal_ms", 0) if row else 0
    added_ms = {"rust": max(least_added, 0.1 * rust_ms), "blood": max(least_added, 0.1 * rust_ms * ratio)}
    rng = random.Random(3)
    peak = peak or memory

    def card_times(ours, pair):
        return cards[ours] if pair != "first" or first_cards is None else first_cards

    base = {"rust": rust_ms, "blood": rust_ms * ratio, "control": rust_ms * control}
    more = {"rust_added": added_ms["rust"], "control_added": added_ms["rust"], "blood_added": added_ms["blood"] * added}
    said, off = answers or (lambda side, pair, place: "a"), behind or (lambda side, pair, place: 0)
    names = {"rust": "r", "blood": "b", "control": "r"} | (programs or {})
    lines = [{"kind": "pairs", "form": FORM, "operation": operation, "input": asked, "clock": clock, "at": at, "name": row or "made up", "row": row, "began": began, "count": count, "warm": 0, "cores": cores, "threads": 2,
              "emptied": emptied, "inputs": inputs, "blood": True, "programs": names, "recordings": {"rust": recording, "blood": recording}}]

    def turn(side, start, pair):
        ours, rounds = side.startswith("blood"), []
        where, factor = (spikes or {}).get(side, (None, 1))
        shift = math.exp(starts_scatter if start % 2 else -starts_scatter) if ours else 1
        for place in range(count):
            slower = shift * (tail[ours] if place == 9 else 1) * (factor if (pair, place) == where else 1) * (first or {}).get(side, 1) ** (pair == "first" and place == 0) * (100 if start in spikes_of and side == "blood" and (pair, place) == ("first", 0) else 1)
            length = 1e6 * (base[side.removesuffix("_added")] * rng.gauss(1, 0.01) * slower + more.get(side, 0))
            on_card = length if clock == "card" else (first_card_ms if ours and pair == "first" and first_card_ms else card_ms[ours]) * 1e6
            waits_ms, waited = untold_ms(side, pair, place, start) if untold_ms else (0, 0)
            rounds.append({**dict.fromkeys(("thread", "process", "chain"), length), "process": length * others[ours], "wall": length / past, "card": on_card, "untold": waits_ms * 1e6 * (not waited), "longer": waits_ms * 1e6 * waited,
                           "cards": card_times(ours, pair), "sent": sends[ours], "outside": outside[ours] * 1e6, "behind": off(side, pair, place)})
        mib = {"private": memory[ours], "committed": memory[ours], "peak_private": peak[ours], "peak_committed": peak[ours], "card": card[ours]}
        return {"rounds": rounds, "answers": [said(side, pair, place) for place in range(count)], "memory": {name: value * 1048576 for name, value in mib.items()}}

    for start in range(starts):
        lines.append({"start": start, "probes": {side: (100.0, 1.0) for side in PROGRAMS}, "rates": {side: 4.7e9 * (rates if side == "blood" else 1) for side in PROGRAMS},
                      "given": {side: 2 * CORES for side in PROGRAMS} | (given or {}), "first": {side: turn(side, start, "first") for side in PROGRAMS},
                      "floor": dict.fromkeys(("rust", "blood"), 200.0), "added_ns": {side: ms * 1e6 for side, ms in added_ms.items()}})
        lines += [{"start": start, "pair": pair, "at": asked, "sides": {side: turn(side, start, pair) for side in SIDES}} for pair in range(pairs)]
        if settled:
            lines += [{"start": start, "at": each, "exact": [settled] * count} for each in (asked, "first")]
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

    def stage(before, waited=0, after=0.0, busiest=0.0, helpers=0.0, timer=0.0, alone=None, gave_up=0):
        return {"wall": 9e6, "alone": (9 if alone is None else alone) * 1e6, "ran": before * 1e6, "before": before * 1e6, "after": after * 1e6, "busiest": busiest * 1e6, "helpers": helpers * 1e6, "timer": timer * 1e6, "waited": waited, "gave_up": gave_up}

    def counted(stages, card=0.0, awaited=0.0, by="chain"):
        return lengths({**dict.fromkeys(("thread", "wall", "process", "outside", "behind", "cards", "sent"), 0), "card": card, "awaited": awaited, "stages": stages}, 4)[by] / 1e6

    check("a chain of 3 ms of work while others do 5 and 8 that nobody waits for, ms", counted([stage(3, busiest=5, helpers=8)]), 3, 0)
    check("a chain of 1 ms, then 2 beside a helper of 3, ms", counted([stage(1, 1, after=2, busiest=3, helpers=3)]), 4, 0)
    check("a chain of 1 ms, then 5 beside a helper of 3, ms", counted([stage(1, 1, after=5, busiest=3, helpers=3)]), 6, 0)
    check("a chain of 1 ms, then 2 beside helpers of 3 that do 30 together, ms", counted([stage(1, 1, after=2, busiest=3, helpers=30)]), 9, 0)
    check("a chain of 1 ms, then a timer of 4 while a helper does 9, ms", counted([stage(1, 1, after=2, busiest=9, helpers=9, timer=4)]), 5, 0)
    check("a chain of 3, 1.5 and 4 ms and 7 on the card, ms", counted([stage(3), stage(0, 1, busiest=1, helpers=6), stage(0, 1, timer=4)], 7e6), 15.5, 0)
    held_up, locked_out = stage(3), stage(3, gave_up=1)
    helped, sent = stage(1, 1, busiest=2, helpers=2, alone=1), stage(1, 1, alone=2, gave_up=1)
    check("9 ms pass and the thread ran 3, but others took the processor from it: untold, ms", counted([held_up], by="untold"), 0, 0)
    check("9 ms pass and the thread ran 3, and it gave up the processor by itself: untold, ms", counted([locked_out], by="untold"), 6, 0)
    check("the same while the card works 6 ms: untold, ms", counted([locked_out], 6e6, by="untold"), 6, 0)
    check("1 ms, then 8 that pass in a wait for a helper's 2: how much longer, ms", counted([helped], by="longer"), 6, 0)
    check("the same with 5 ms of the card behind the clock: how much longer, ms", counted([helped], 5e6, by="longer"), 6, 0)
    check("the same with 5 ms of the card that the frame waited for: how much longer, ms", counted([helped], 5e6, 5e6, by="longer"), 1, 0)
    for_the_card = stage(0, 1, alone=0)
    check("a wait for a helper, 9 ms for the card's 8, and 2 of the card behind the clock: how much longer, ms", counted([helped, for_the_card], 10e6, 8e6, by="longer"), 7, 0)
    check("the same: the chain, ms", counted([helped, for_the_card], 10e6, 8e6), 13, 0)
    check("the same with a wait of the thread's own before it: untold and longer, ms", counted([sent], by="untold") * 100 + counted([sent], by="longer"), 107, 0)
    check("no input left out in turns of 18 and a last one of 17", float(pace_judge.uneven(125, [(18 * at, 18) for at in range(6)] + [(108, 17)]) == ""), 1, 0)
    check("the last of six left out", float(pace_judge.uneven(6, [(0, 5)] * 24) == "1 of the row's 6 inputs were left out: 5"), 1, 0)
    check("many of 125 left out, and which", float(pace_judge.uneven(125, [(0, 10), (11, 3)]) == "112 of the row's 125 inputs were left out: 10, 14 to 124"), 1, 0)
    check("five of six done twice as often, and which", float("some were done 24 times in a start and others 48 times: 0 to 4" in pace_judge.uneven(6, [(0, 11)] * 24)), 1, 0)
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
    ends("one answer to every input", "the input does nothing", inputs=10)
    ends("an answer to each input", "", inputs=10, answers=lambda side, pair, place: str(pair))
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
    ordinary, drag, still = (row_named(name) for name in ("dashboard_page_switch_cold", DRAG, "map_pan_warm_p50"))
    spain, tighter = ordinary["recordings"]
    check("what stands beside a row: its number, inputs, percentile, goal in ms and whether it is held against the row's baseline", drag["number"] + drag["inputs"] / 10 + drag["at"] / 1e4 + drag["goal_ms"] / 1e6, 141.609504, 1e-9)
    alone = row_named("dashboard_scroll_cold_p50 beside")
    check("the first notch alone: its number, one input, and no goal but a tenth of Rust in the same run", float((alone["number"], alone["inputs"], goal_ms(alone), pace_judge.one_of_all(alone)) == (111, 1, None, ("", None))), 1, 0)
    cold = row_named("map_drag_cold_p50")
    check("the drag with nothing in memory: a tenth of Rust and of the baseline, by the median", float((cold["number"], "at" in cold, round(goal_ms(cold), 6), pace_judge.one_of_all(cold)[0]) == (41, False, 0.206, "median")), 1, 0)
    with contextlib.suppress(Failed):
        row_named("dashboard_seek_cold_p50 beside")
        check("a row that nothing stands beside is refused", 0, 1, 0)

    def row_run(row, share_of_baseline, **changes):
        count, several = row["inputs"] * math.ceil(10 / row["inputs"]), row["inputs"] > 1 and {"answers": lambda side, pair, place: str(place % row["inputs"])}
        return made_up(**{"inputs": row["inputs"], "count": count} | (several or {}) | {"row": row["name"], "operation": row["number"], "recording": spain, "clock": "chain", "at": row.get("at", 0), "rust_ms": row["baseline_ms"] * share_of_baseline, "past": 0.9} | changes)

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
    waits, card, own, cores, inputs = "no wait untold", "the card's time of every picture", "the row's own operation and recording", "held to four cores", "every input of the row"
    lengths_of = {"a tenth of Rust", "a tenth of the baseline"}
    stays_open("0.025 ms in every round that the thread waits and does not say", {waits}, ordinary, 0.8, untold_ms=in_rounds(0.025, 0, "all"))
    stays_open("the same in one round of a start", {waits}, ordinary, 0.8, untold_ms=in_rounds(0.025, 0, (4, 6)))
    stays_open("the same in the very first round", {waits}, ordinary, 0.8, untold_ms=in_rounds(0.025, 0, ("first", 0)))
    stays_open("the same in a picture that takes the card 2 ms", {waits}, ordinary, 0.8, card_ms=(2, 2), untold_ms=in_rounds(0.025, 0, "all"))
    stays_open("the same in one round of one start among 1,400", {waits}, ordinary, 0.8, untold_ms=lambda side, pair, place, start: (0.025 * (side == "blood" and (pair, place, start) == (4, 6, 2)), 0))
    stays_open("2.3 ms that the thread waits, in a picture that takes the card 2.3", {waits} | lengths_of, ordinary, 0.8, card_ms=(2.3, 2.3), untold_ms=in_rounds(2.3, 0, "all"))
    fails("0.015 ms that the thread waits", set(), ordinary, 0.8, untold_ms=in_rounds(0.015, 0, "all"))
    named = tell(Run(row_run(ordinary, 0.8, untold_ms=lambda side, pair, place, start: (0.025 * (side == "blood" and (pair, place, start) == (4, 6, 2)), 0))), quiet)["conditions"][waits][1]
    check(f"{ordinary['name']}, a wait that nobody told of: that its place is named", float("most of all for 25.00 us in start 3, pair 5, round 7" in named), 1, 0)
    fails("20 ms in every round, each time in all starts but one", set(), ordinary, 0.8, untold_ms=lambda side, pair, place, start: (20 * (start != place), 1))

    def cold_in_most(side, pair, place, start):
        return 200 * (side == "blood" and (pair, place) == (4, 6) and start != 7), 1

    left_out = []
    tell(Run(row_run(ordinary, 0.8, untold_ms=cold_in_most)), left_out.append)
    check(f"{ordinary['name']}, one wait of 200 ms in all starts but one: that it is told as left out, and where", float("longer than in the best start: 0.00 us at the median, 200.000 ms in half of the starts in pair 5, round 7" in " ".join(left_out)), 1, 0)
    fails("waits 0.7 ms longer than what they were for, 4.4 in all", set(), ordinary, 0.8, untold_ms=in_rounds(0.7, 1, "all"))
    stays_open("waits 2.3 ms longer than what they were for, 6 in all", lengths_of, ordinary, 0.8, untold_ms=in_rounds(2.3, 1, "all"))
    stays_open("one wait 60 ms longer than what it was for", {slowest}, ordinary, 0.8, untold_ms=in_rounds(60, 1, (4, 6)))
    stays_open("the first wait after the start 60 ms longer than what it was for", {first, slowest}, ordinary, 0.8, untold_ms=in_rounds(60, 1, ("first", 0)))
    pan = row_named("dashboard_pan_warm_p50")
    stays_open("0.012 ms in one round that nobody told of, where the goal is 0.099", {waits}, pan, 1, ratio=0.05, untold_ms=in_rounds(0.012, 0, (4, 6)))
    fails("0.008 ms in every round that nobody told of, where the goal is 0.099", set(), pan, 1, ratio=0.05, untold_ms=in_rounds(0.008, 0, "all"))
    stays_open("0.008 ms in one round that nobody told of, where a tenth of Rust is 0.06", {waits}, still, 0.6 / still["baseline_ms"], ratio=0.05, untold_ms=in_rounds(0.008, 0, (4, 6)))
    stays_open("0.19 ms in every round that nobody told of, where the goal is 0.099", {waits} | lengths_of, pan, 1, untold_ms=in_rounds(0.19, 0, "all"))
    stays_open("waits 0.03 ms longer than what they were for, where the goal is 0.099", lengths_of, pan, 1, untold_ms=in_rounds(0.03, 1, "all"))
    stays_open("the time of the card is missing in the first turn alone", {card}, ordinary, 0.8, first_cards=0)
    stays_open("Blood says nothing of the card", {card}, ordinary, 0.8, sends=(1, None), cards=(1, 0))
    stays_open("Rust says nothing of the card", {card}, ordinary, 0.8, sends=(None, 1), cards=(0, 1))
    stays_open("the time of one half of the picture is missing", {card}, ordinary, 0.8, sends=(1, 2))
    fails("nothing had to be drawn anew", set(), ordinary, 0.8, sends=(1, 0), cards=(1, 0))
    stays_open("90 rounds", {"enough rounds"}, ordinary, 0.8, starts=5, pairs=1, count=9)
    stays_open("99 rounds", {"enough rounds"}, ordinary, 0.8, starts=9, pairs=10, count=1)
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
    stays_open("five of six jumps", {inputs}, drag, 3, ratio=0.5, count=5)
    stays_open("one of six jumps half as often as the others", {inputs}, drag, 3, ratio=0.5, count=11)
    stays_open("twenty of 125 changes", {inputs}, row_named("dashboard_storm_seek_near_p95"), 1, count=20)
    fails("half of Rust and below 4 ms", set(), drag, 3, ratio=0.5)
    whole, turn_goal, first_goal = "the goal", "the goal in the first turn after the start", "the goal in the first round after the start"
    fails("3.95 ms, give or take", {whole, turn_goal, first_goal}, drag, 3, ratio=0.633, starts_scatter=0.06)
    fails("a control of 1.05, where the ratio is not judged", set(), drag, 3, ratio=0.5, control=1.05)
    fails("9 ms in every twelfth frame", {whole, turn_goal}, drag, 3, ratio=0.3, tail=(1.0, 5.0))
    fails("9 ms in the very first frame alone", {turn_goal, first_goal}, drag, 3, ratio=0.3, first={"blood": 5})
    load = row_named("recording_first_open")
    fails("the first opening of each start alone takes 4 s, one of twenty", {first_goal}, load, 1, ratio=0.0005, starts=5, pairs=1, count=20, first={"blood": 100})
    stays_open("the first opening of each start alone waits 4 s longer than what for", {first_goal}, load, 1, ratio=0.0005, starts=5, pairs=1, count=20, untold_ms=in_rounds(4000, 1, ("first", 0)))
    fails("an opening of 14 ms whose 100 ms of added work read as 115", set(), load, 1, ratio=14 / load["baseline_ms"], added=1.15, count=20)
    for row, share, blood_ms in ((load, 1, 14), (load, 1, 150), (load, 1, 855), (drag, 3, 0.7), (drag, 3, 2)):
        for seen in (0.0, 0.5, 1.3):
            off = tell(Run(row_run(row, share, ratio=blood_ms / row["baseline_ms"] / share, added=seen, **({} if row is drag else {"count": 20}))), quiet)
            check(f"{row['name']}, {blood_ms} ms, and {seen:.0%} of the added work is read back: that it counts for nothing", float(off["faults"] == ["what was added to blood is not read back"]), 1, 0)
    fails("the first opening of one start in twenty takes 4 s", set(), load, 1, ratio=0.0005, pairs=1, count=20, spikes_of=[7])
    fails("the first openings of two starts in twenty take 4 s", {first_goal}, load, 1, ratio=0.0005, pairs=1, count=20, spikes_of=[7, 8])
    stays_open("frames of 3 ms with waits 1.5 longer than what they were for", {whole, turn_goal, first_goal}, drag, 3, ratio=0.5, untold_ms=in_rounds(1.5, 1, "all"))
    fails("ten times the old baseline, which stood still", set(), still, 100, ratio=0.09)
    fails("a fifth of Rust", {"a tenth of Rust"}, still, 1, ratio=0.2)
    third = row_named("dashboard_seek_warm_p50")
    fails("waits 200 ms longer than what they were for, at one input of three", set(), third, 5, ratio=0.01, untold_ms=lambda side, pair, place, start: (200 * (side == "blood" and place % 3 == 2), 1))
    stays_open("the same at two inputs of three", lengths_of, third, 5, ratio=0.01, untold_ms=lambda side, pair, place, start: (200 * (side == "blood" and place % 3 > 0), 1))
    times = [{"began": f"2026-01-01 1{at}:00:00", "ended": f"2026-01-01 1{at}:10:00"} for at in range(5)]
    good = [row_run(ordinary, 0.8, emptied=at == 1, **time) for at, time in enumerate(times[:3])]

    def judged(what, wanted, files, says="", but=None):
        said = []
        code = pace_judge.judge(files, said.append)
        right = says in " ".join(said) if but is None else but not in " ".join(said)
        check(f"{what}: how the row is judged{', and that it says ' + repr(says) if says and but is None else ''}", code if right else -1, wanted, 0)

    def on_a_free_machine(passed_ms, row=drag, at=0, busy=0.001, first_ms=None, behind=0, answer=str, ended=True, rounds=12, starts=4, emptied=None, **note):
        """`passed_ms` in every round, `first_ms` in the first of a start, and the answer to each input by its number."""
        lines = [{"kind": "free", "form": FORM, "row": row["name"], "operation": row["number"], "input": 0, "inputs": row["inputs"], "warm": 0, "program": "b", "recordings": {"blood": spain}, "cores": CORES, "threads": 1,
                  "emptied": at == 1 if emptied is None else emptied, "began": times[at]["began"]} | note]
        for start in range(starts):
            lines.append({"start": start, "resting": busy, "given": lines[0]["cores"] * lines[0]["threads"]})
            for pair, marked in itertools.product(range(3), (0, 1)):
                lengths_ms = [first_ms if first_ms and not pair and not marked and not place else passed_ms for place in range(rounds)]
                lines.append({"start": start, "at": 0, "marked": marked, "first": not pair and not marked, "answers": [answer(place % row["inputs"]) for place in range(rounds)],
                              "rounds": [{"wall": ms * 1e6, "card": 0.0, "behind": behind * ((pair, place, start) == (1, 7, 2)), **({"chain": 0.8e6 * ms} if marked else {})} for place, ms in enumerate(lengths_ms)]})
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
    judged("a run on Spain's other form", FOR_NOTHING, [*good[:2], row_run(ordinary, 0.8, recording=tighter, **times[2])], "not of the same operation, inputs and recording")
    judged("a run of another input", FOR_NOTHING, [*good[:2], row_run(ordinary, 0.8, asked=3, **times[2])], "not of the same operation, inputs and recording")
    judged("three runs of a stand-in", FOR_NOTHING, [row_run(ordinary, 0.8, operation=2011, emptied=at == 1, **times[at]) for at in range(3)], "operation 2011, the row's is 3")
    def three(row=ordinary, share=0.8, **changes):
        return [row_run(row, share, emptied=at == 1, **times[at], **changes) for at in range(3)]

    waits = [*good[:2], row_run(ordinary, 0.8, untold_ms=in_rounds(0.025, 0, (4, 6)), **times[2])]
    judged("a wait in one run that nobody told of, and in the others not", FOR_NOTHING, waits, "no wait untold stays open in 1 of 3 runs")
    judged("three right runs with waits 0.7 ms longer than what they were for", COUNTS, three(untold_ms=in_rounds(0.7, 1, "all")), "with all that passed beyond the chain 0.0951")
    judged("a wait in every run that nobody told of", FOR_NOTHING, three(untold_ms=in_rounds(200, 0, (4, 6))), "no wait untold stays open in 3 of 3 runs")
    judged("a wait in every run that nobody told of, and that a free machine does not show", FOR_NOTHING, [*three(untold_ms=in_rounds(200, 0, "all")), on_a_free_machine(4.3, ordinary)], "no wait untold stays open in 3 of 3 runs")
    judged("waits 200 ms longer than what they were for, and a free machine does not show it", FOR_NOTHING, [*three(untold_ms=in_rounds(200, 1, "all")), on_a_free_machine(4.3, ordinary)], "a tenth of the baseline stays open in 3 of 3 runs")
    judged("waits 200 ms longer in one run, and in the others not", COUNTS, [*good[:2], row_run(ordinary, 0.8, untold_ms=in_rounds(200, 1, "all"), **times[2])], "MET")
    judged("waits 200 ms longer in each run, and in each it is another half of the starts", COUNTS, [row_run(ordinary, 0.8, emptied=at == 1, **times[at], untold_ms=lambda side, pair, place, start, at=at: (200 * ((start + place + at) % 3 > 0), 1)) for at in range(3)], "than in the best start: 200.000 ms at the median")
    judged("three right runs, and no wait took longer than in the best start", COUNTS, good, "than in the best start: nothing")
    judged("a miss in runs with a wait that nobody told of", FOR_NOTHING, three(ratio=0.3, untold_ms=in_rounds(200, 0, (4, 6))), "a tenth of Rust fails where another stays open in 3 of 3 runs")
    judged("three right runs and one on a free machine", COUNTS, [*good, on_a_free_machine(4.3, ordinary)], "on the free machine 1.25 to 1.25 times the chain passes")
    judged("a stand-in that misses the goal", FOR_NOTHING, [*three(drag, 3, ratio=5, card_ms=(0.5, 0.5), operation=2011), *free(30, operation=2011)], "the goal fails where another stays open in 3 of 3 runs")
    judged("one run that misses, another recording in the others", NOT_MET, [row_run(ordinary, 0.8, ratio=0.3, **times[0]), *(row_run(ordinary, 0.8, recording="fixture", **times[at]) for at in (1, 2))], "a tenth of Rust fails in 1 of 3 runs")
    drags = drags_of(row_run, drag, times)
    judged("a goal in milliseconds without a free machine", FOR_NOTHING, drags, "0 runs at different times on a free machine")
    judged("a goal in milliseconds, 3.2 ms pass on a free machine and 0.5 on the card", COUNTS, [*drags, *free(3.2)], f"{DRAG}: MET; 3 of 3 pair runs count, 3 of 3 on a free machine")
    judged("a goal in milliseconds, 3.8 ms pass on a free machine and 0.5 on the card", NOT_MET, [*drags, *free(3.8)], "together 4.300 ms")
    judged("a goal in milliseconds, one frame in ten of 3.8 ms", NOT_MET, [*drags, *free(3.2)[:2], tenth_slower(on_a_free_machine(3.2, at=2), 3.8)], "together 4.300 ms")
    judged("a goal in milliseconds, the first frame of a start on a free machine takes 5 ms", NOT_MET, [*drags, *free(3.2, first_ms=5)], "5.000 ms pass on a free machine in the first turn after the start")
    judged("a goal in milliseconds, the same where the first turn has so many frames that one is no twentieth", NOT_MET, [*drags, *free(3.2, first_ms=5, rounds=24)], "5.000 ms pass on a free machine in the first round after the start")
    judged("a goal in milliseconds, the card takes 2 ms in the first turn after the start", NOT_MET, [*three(drag, 3, ratio=0.5, card_ms=(0.5, 0.5), first_card_ms=2, starts=5, pairs=24), *free(3.2)], "in the first turn after the start and 2.000 ms the card takes, together 5.200 ms")
    judged("a goal in milliseconds, five of six jumps on the free machine", FOR_NOTHING, [*drags, *free(3.2, rounds=5, starts=8)], "1 of the row's 6 inputs were left out")
    judged("a goal in milliseconds, two runs on a free machine", FOR_NOTHING, [*drags, *free(3.2)[:2]], "2 runs at different times on a free machine")
    judged("a goal in milliseconds, three runs on a free machine at once", FOR_NOTHING, [*drags, *(on_a_free_machine(3.2, emptied=True) for _ in range(3))], "1 runs at different times on a free machine")
    judged("a goal in milliseconds, the cache never emptied on a free machine", FOR_NOTHING, [*drags, *free(3.2, emptied=False)], "no run with the cache emptied on a free machine")
    judged("a goal in milliseconds, others work a little on the free machine", FOR_NOTHING, [*drags, *free(3.2, busy=0.03)], "the machine was busy for 3.0%")
    judged("a goal in milliseconds, eight whole cores", FOR_NOTHING, [*drags, *free(3.2, cores=8)], "8 cores of 1 threads each asked for, 8 threads given")
    judged("a goal in milliseconds, one round a turn", FOR_NOTHING, [*drags, *free(3.2, rounds=1)], "12 rounds in 4 starts are too few")
    judged("a goal in milliseconds, 90 rounds", FOR_NOTHING, [*drags, *free(3.2, starts=5, rounds=6)], "90 rounds in 5 starts are too few")
    judged("a goal in milliseconds, two starts", FOR_NOTHING, [*drags, *free(3.2, starts=2, rounds=24)], "144 rounds in 2 starts are too few")
    judged("a goal in milliseconds, one of four runs on a free machine is held up by others", FOR_NOTHING, [*drags, *free(3.2), on_a_free_machine(3.2, at=3, busy=0.2)], "the machine was busy for 20.0%")
    judged("a goal in milliseconds, no picture on the free machine", FOR_NOTHING, [*drags, *free(3.2, answer=lambda place: None)], "288 of 288 rounds showed no picture")
    judged("a goal in milliseconds, one answer to every input", FOR_NOTHING, [*drags, *free(3.2, answer=lambda place: "a")], "the input does nothing")
    judged("a goal in milliseconds, a free run that was broken off", FOR_NOTHING, [*drags, *free(3.2, ended=False)], "it was broken off")
    judged("a goal in milliseconds, a stand-in on the free machine", FOR_NOTHING, [*drags, *free(3.2, operation=2011)], "operation 2011, the row's is 141")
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
    a `slow` one takes a hundred times as long in its very first round, one with `inputs=6,5,40` forty times as long at every sixth input, one with `new=101,24`
    24 times as long in its first 101 rounds, one with `jumps=0.25,10` ten times as long in a quarter of its rounds, whichever they are, a `blind` one shows no picture, a `cardless` one doesn't say how long the
    card took, the `same` one answers alike in every round of a turn, one `of=6` begins again after so many inputs, one that `waits` does so for
    20 ms in the last round of a turn and tells nobody, one with `held=20` takes 20 ms longer than it should in each wait that it tells of. The card takes a tenth of a round,
    or `card=2.2` ms; an `awaited` one says that the frame waited for it."""

    def start(self, words, threads):
        self.length_ms, self.words, self.done, self.processors_given = float(words[1]), words[2:], 0, threads or 16
        self.rng, self.lines = random.Random(self.name), deque([f"pace 5 1000000000 10000000 1.0 {self.processors_given} 1000"])

    def told(self, name, *otherwise):
        return next((tuple(map(float, word.removeprefix(name + "=").split(","))) for word in self.words if word.startswith(name + "=")), otherwise)

    def line(self):
        return self.lines.popleft()

    def end(self):
        pass

    @staticmethod
    def stage_line(length, waited, unsaid, held):
        if waited:
            return f"{(length + held) / 100:.0f}:0:0:0:0:{length:.0f}:{length:.0f}:0:1:0"
        return f"{(length + unsaid) / 100:.0f}:{(length + unsaid) / 100:.0f}:{length:.0f}:{length:.0f}:0:0:0:0:0:{int(unsaid > 0)}"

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
                (rounds, longer), (period, first, times), (share, higher) = self.told("new", int("slow" in self.words), 100), self.told("inputs", 1, 1, 1), self.told("jumps", 0, 1)
                length *= (longer if self.done < rounds else 1) * (times if (at + place) % period >= first else 1) * (higher if share and self.rng.random() < share else 1)
                self.done += 1
            behind = int("never" in self.words or "late" in self.words and place % 3 == 0 and not flags & SETTLED)
            stages = [length / 2] * 2 if place % 2 else [length / 4, length / 2, length / 4]
            unsaid, held, card = 20e6 * ("waits" in self.words and place == warm + count - 1), self.told("held", 0)[0] * 1e6, self.told("card", length / 1e7)[0] * 1e6
            told = [self.stage_line(stage, at == 1, unsaid * (at == 0), held) for at, stage in enumerate((*stages, extra))] if flags & COUNT_STAGES else []
            cards, answer = int("cardless" not in self.words), "-" if "blind" in self.words else f"{operation:04x}{(at + place * ('same' not in self.words)) % int(self.told('of', 1 << 40)[0]) - behind:012x}"
            self.lines.append(" ".join([f"sample {length + extra - stages[1]:.0f} {(length + extra) / 100:.0f} {length + extra:.0f} {after * 1000} {card:.1f} {card * ('awaited' in self.words):.1f} {cards} 1 {answer} {behind}", *told]))
        self.lines.append(" ".join(["done", *[str(80 << 20)] * 5]))


def prove_commands(check):
    """`run`, `chain` and `judge` as they are called, on made-up programs."""
    import pace
    clock, ticks = itertools.count(), itertools.count()
    pace.REST_S = 0.0
    pace.now = lambda: f"2026-01-01 10:{next(clock):05}"
    pace.threads_a_core = lambda: 2
    pace.machine_ticks = lambda: (next(ticks),) * 2
    spain = next(iter(row_named(DRAG)["recordings"]))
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

        def paired(out, rust, blood, *more, row=DRAG):
            return call("run", "--row", row, "--rust", rust, "--blood", blood, "--starts", 5, "--pairs", 4, "--out", Path(folder) / out, *more)

        def kept(name):
            return [json.loads(line) for line in (Path(folder) / name).read_text(encoding="utf-8").splitlines()]

        rust, blood = program(6, "late"), program(1.5)
        ends = [paired("first", rust, blood), paired("emptied", rust, blood, "--empty-cache"), paired("last", rust, blood)]
        check("made-up programs, three runs: how they end", sum(code for code, *_ in ends), 0, 0)
        check("made-up programs: Blood's length with a tenth of it on the card, ms", ends[0][2]["length_blood"][0] / 1e6, 1.65, 0.02)
        check("made-up programs: Blood's length with the cache emptied, ms", ends[1][2]["length_blood"][0] / 1e6, 3.3, 0.04)
        check("made-up programs, a cold row: Rust's share of exact rounds, the first of each turn among them", ends[0][2]["exact_rust"], 2 / 3, 0.001)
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
              float([name for name, (holds, _) in paired("slow too", rust, program(1.5, "slow"))[2]["conditions"].items() if holds is False] == ["the goal in the first turn after the start", "the goal in the first round after the start"]), 1, 0)
        prove_turns(check, paired, kept, program, Path(folder), call)
        prove_together(check, paired, kept, program, Path(folder))
        few = call("run", "--row", "recording_first_open", "--rust", program(50, "same"), "--blood", program(5, "same"), "--rust-count", 1, "--starts", 5, "--pairs", 1, "--count", 10, "--out", Path(folder) / "few")
        check("a made-up Rust that does one round where Blood does ten: how it ends", few[0], COUNTS, 0)
        check("a made-up Rust that does one round where Blood does ten: rounds of both in a start", sum(len(one["rounds"]) for line in kept("few")[1:3] for turns in (line.get("first", {}), line.get("sides", {})) for one in turns.values()), 12 + 24, 0)
        check("a made-up Rust that does fewer rounds of a row that is judged by them: how it ends", paired("fewer", rust, blood, "--rust-count", 1)[0], 1, 0)
        warm = paired("warm", program(50, "late"), program(4), row="dashboard_page_switch_warm")
        check("a made-up run of a warm row: rounds of the first turn, the one that warms up among them", len(Run(kept("warm")).starts[0]["first"]["blood"]["rounds"]), 6, 0)
        check("a made-up run of a warm row: how the answers come out where Rust is late in the first turn", sum(Run(kept("warm")).answers()[:3]) + warm[2]["counts"], 1, 0)
        for first, more in (("three", ("--row", DRAG)), ("two", ("--operation", 3))):
            code, told, _ = call("chain", *more, "--program", blood, "--wall", "--starts", 1, "--pairs", 4, "--out", Path(folder) / "other")
            check(f"a chain whose rounds have two stages or three, {first} at first: how it ends", code, 0, 0)
            check(f"a chain whose rounds have two stages or three, {first} at first: rounds with a third", float(any(f"in {some} rounds" in told for some in ("8 of 20", "12 of 20", "12 of 24"))), 1, 0)
        code, told, _ = call("chain", "--operation", 3, "--program", program(1.5, "waits"), "--starts", 3, "--pairs", 4, "--count", 5)
        check("a chain with 20 ms in one round of a turn that nothing accounts for: that it says so", float("A WAIT THAT NOBODY TOLD OF in 12 of the 63 rounds" in told), 1, 0)
        for how, more in (((), "20.000"), (("awaited",), "19.850")):
            code, told, _ = call("chain", "--operation", 3, "--program", program(1.5, "held=20", *how), "--starts", 3, "--pairs", 4)
            check(f"a chain with 20 ms more in each wait than what it was for, {'the card in it' if how else 'and the card behind it'}: that it says so", float(f"took {more} ms longer than what they were for" in told), 1, 0)
        names = ["first", "emptied", "last"]

        def alone(name, command, *more):
            call("chain", "--row", DRAG, "--program", command, "--wall", "--starts", 3, "--pairs", 8, "--out", Path(folder) / name, *more)
            return name

        def judged(what, wanted, *free):
            check(f"made-up programs, {what}: how they are judged", call("judge", *(Path(folder) / name for name in (*names, *free)))[0], wanted, 0)

        plain = [alone("free", blood), alone("free emptied", blood, "--empty-cache"), alone("free last", blood)]
        lines = kept("free")
        rounds = [one for line in lines if "rounds" in line for one in line["rounds"]]
        check("a chain with a tenth of it on the card, ms", median([one["chain"] for one in rounds if "chain" in one]) / 1e6, 1.65, 0.02)
        check("what passed on a free machine, ms", median([one["wall"] for line in lines if "rounds" in line and not line["marked"] for one in line["rounds"]]) / 1e6, 1.5, 0.02)
        check("rounds on a free machine, the first turns and what the program does alone", len(rounds), 3 * 8 * 6 * 2, 0)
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


def prove_turns(check, paired, kept, program, folder, call):
    """That a row's runs do all of its inputs without being told, and that none of them can hide a slow one."""
    storm = "dashboard_storm_seek_near_p95"
    paired("storm", program(100), program(4), "--pairs", 0, "--starts", 5, row=storm)
    lines = kept("storm")
    turns = [(line["at"], len(line["sides"]["blood"]["rounds"])) for line in lines if "pair" in line and line["start"] == 0]
    check("a storm of 125 changes: turns in a start, and rounds that each does", len(turns) * 1000 + sum(count for _, count in turns), 28_000 + 4 * 125, 0)
    check("a storm of 125 changes: how the row's inputs come out", float(pace_judge.uneven(125, turns) == ""), 1, 0)
    check("a storm of 125 changes, one too few pairs: that the row stays open", paired("storm short", program(100), program(4), "--pairs", 6, row=storm)[2]["conditions"]["every input of the row"][0] is None, True, 0)
    check("a storm that is slow from its tenth change on: conditions that fail", float(paired("storm slow", program(100), program(4, "inputs=125,10,100"), "--pairs", 0, "--starts", 5, row=storm)[2]["conditions"]["a tenth of the baseline"][0] is False), 1, 0)

    def of_a_run(row, rust, blood):
        told = paired("one run", rust, blood, "--pairs", 0, row=row)[2]
        return told["length_blood"][0] / 1e6, told["ratio"], told["conditions"]

    changes = "dashboard_storm_change"
    length, _, held = of_a_run(changes, program(63.78), program(2.5, "inputs=300,240,24"))
    check("a storm whose last 60 changes of 300 take 60 ms, the others 2.5, a tenth of it on the card: the mean of all, ms", length, 15.4, 0.1)
    check("a storm whose last 60 changes of 300 take 60 ms, the others 2.5: that the row is missed", float(held["a tenth of the baseline"][0] is False), 1, 0)
    length, _, held = of_a_run(changes, program(63.78), program(2.5, "new=101,24"))
    check("a storm that takes 60 ms a change in the first five turns after the start, then 2.5: each input with all its rounds, ms", length, 7.735, 0.05)
    check("a storm that takes 60 ms a change in the first five turns after the start, then 2.5: that the row is missed", float(held["a tenth of the baseline"][0] is False), 1, 0)
    length, ratio, held = of_a_run("dashboard_drag_settle", program(60, "inputs=4,3,2"), program(1.2, "inputs=4,3,13"))
    check("a drag that settles in 1.2 ms three times and once in 15.6, a tenth of it on the card: the slowest, ms", length, 17.16, 0.1)
    check("a drag that settles in 1.2 ms three times and once in 15.6, beside Rust's 60 and once 120: the slowest beside the slowest", ratio, 0.13, 0.002)
    check("a drag that settles in 1.2 ms three times and once in 15.6: that the row is missed", float(held["a tenth of the baseline"][0] is False), 1, 0)
    check("a drag that settles, in turns of two sweeps: how it ends", paired("two sweeps", program(119), program(5), "--count", 2, "--pairs", 12, row="dashboard_drag_settle")[0], FOR_NOTHING, 0)
    seek = "map_seek_warm_p50"
    for how, what, holds in ((("card=2.2",), "the card takes 2.2 behind the clock", None), (("card=2.2", "awaited"), "that is the card's time", True)):
        _, _, held = of_a_run(seek, program(70), program(4, "held=2.2", *how))
        check(f"a seek of 4 ms with a wait 2.2 longer than what helpers did, and {what}: whether 8.4 ms or 6.2 are held against 7", float(held["a tenth of the baseline"][0] is holds), 1, 0)
    for row, blood, more in (("recording_first_open", program(14, "same"), 100), (DRAG, program(0.2), 0.4), (DRAG, program(20), 2.2)):
        paired("added", program(50, "same"), blood, "--pairs", 1, row=row)
        check(f"{row}: work added to Blood, ms", median([line["added_ns"]["blood"] for line in kept("added") if "added_ns" in line]) / 1e6, more, 0.02 * more)

    def judged(what, wanted, row, rust, blood, *more, free=(), told=""):
        files = [folder / f"{what}{kind}{at}" for kind in ("pair", "free") for at in range(3)]
        for at in range(3):
            call("run", "--row", row, "--rust", rust, "--blood", blood, "--out", files[at], *more, *["--empty-cache"][at != 1:])
            call("chain", "--row", row, "--program", blood, "--wall", "--out", files[3 + at], *free, *["--empty-cache"][at != 1:])
        code, said, _ = call("judge", *files)
        check(f"{told or what}, by the commands as the head of pace.py writes them: how the row is judged", code, wanted, 0)
        return said

    prove_medians(check, paired, kept, program, judged)
    few = ("--starts", 5, "--pairs", 1, "--count", 20)
    said = judged("six jumps of 1.5 ms", COUNTS, DRAG, program(6), program(1.5))
    check("six jumps of 1.5 ms, a goal at the 95th percentile: that the verdict says nothing of a median", float(BY_THE_MEDIAN not in said), 1, 0)
    judged("six jumps of 1.5 ms once more, with a round to warm up", COUNTS, "map_drag_warm_p50", program(6), program(1.5))
    judged("six jumps of 1.5 ms, the last of 60", NOT_MET, DRAG, program(6), program(1.5, "inputs=6,5,40"))
    judged("openings of 40 ms", COUNTS, "recording_first_open", program(850, "same"), program(40, "same"), "--rust-count", 1, *few, free=("--starts", 6, "--pairs", 3, "--count", 20))
    said = judged("openings of 40 ms, the first of each start 4 s", NOT_MET, "recording_first_open", program(850, "same"), program(40, "slow", "same"), "--rust-count", 1, *few, free=("--starts", 6, "--pairs", 3, "--count", 20))
    check("openings of 40 ms, the first of each start 4 s: that both name the first round", float("the goal in the first round after the start fails in 3 of 3 runs" in said and "pass on a free machine in the first round after the start" in said), 1, 0)


def prove_together(check, paired, kept, program, folder):
    """Several rows in one process, what only proves the method in one pair of four, and the rows that are judged on the rounds of others."""
    import pace
    kinds, begun = ["dashboard_storm_seek_near_p50", "dashboard_storm_seek_far_p50", "dashboard_storm_page_p50"], []

    def begin(command, threads=0):
        begun.append(command)
        return MadeUp(command, threads)

    def words(name, *more):
        return pace.read_words(["run", "--row", name, "--rust", program(100), "--blood", program(4), "--starts", "5", "--proof-every", "4", "--seconds", "0.001", "--out", str(folder / name), *more])

    with contextlib.redirect_stdout(io.StringIO()):
        codes = pace.together([words(name) for name in kinds], begin)
    check("three rows in one process: how their runs end", sum(codes), 0, 0)
    check("three rows in one process: programs that were started in five starts", len(begun), 15, 0)
    pairs = {name: [line for line in kept(name) if "pair" in line and line["start"] == 0] for name in kinds}
    check("three rows of 125, 84 and 91 inputs that may take no time: pairs of each in a start", float([len(held) for held in pairs.values()] == [7, 5, 5]), 1, 0)
    check("the control in one pair of four: the pairs that it did", float([line["pair"] for line in pairs[kinds[0]] if "control" in line["sides"]] == [0, 4]), 1, 0)
    check("work added to Rust in the same pairs, and to Blood in all", float([(line["pair"] in (0, 4)) == ("rust_added" in line["sides"]) and "blood_added" in line["sides"] for line in pairs[kinds[0]]] == [True] * 7), 1, 0)
    check("the control in one pair of four: how the run ends", tell(Run(kept(kinds[0])), quiet)["code"], COUNTS, 0)
    whole = Run(pace_judge.put_together(row_named("dashboard_storm_change"), [kept(name) for name in kinds]))
    told = tell(whole, quiet)
    check("the storm of all changes, put together of its three kinds: how it ends", told["code"], COUNTS, 0)
    check("the storm of all changes, put together of its three kinds: rounds that count in a start", sum(len(pair["sides"]["blood"]["rounds"]) for pair in whole.groups[0]), 300, 0)
    check("the storm of all changes, put together of its three kinds: Blood's length, ms", told["length_blood"][0] / 1e6, 4.4, 0.05)
    check("the near seeks at the 95th percentile, by the run at the median: how it ends", tell(Run(pace_judge.put_together(row_named("dashboard_storm_seek_near_p95"), [kept(kinds[0])])), quiet)["code"], COUNTS, 0)
    with contextlib.suppress(Failed):
        apart = kept(kinds[1])
        pace_judge.put_together(row_named("dashboard_storm_change"), [kept(kinds[0]), [apart[0] | {"began": "another day"}, *apart[1:]], kept(kinds[2])])
        check("runs of different starts are not put together", 0, 1, 0)
    once = paired("rust once", program(6, "late", "of=6"), program(1.5, "of=6"), "--rust-beside", "--rust-count", 6, "--count", 12, "--pairs", 1)
    check("Rust beside a goal, each jump once and without a control: how it ends", once[0], COUNTS, 0)
    check("Rust beside a goal: rounds of both in a pair", sum(len(one["rounds"]) * (100 if side.startswith("blood") else 1) for side, one in next(line for line in kept("rust once") if "pair" in line)["sides"].items()), 2406, 0)
    check("a row that is judged by Rust's length is refused Rust beside it", paired("refused", program(100), program(4), "--rust-beside", row="dashboard_page_switch_cold")[0], 1, 0)


def prove_medians(check, paired, kept, program, judged):
    """Rows called _p50, by the lead's word of 25 December: three runs each that the mean of the inputs would have judged the other way.
    An emptied cache makes every round of a made-up program twice as long."""
    def by_the_mean(row, run):
        """Whether the row would hold in a run by the mean of its inputs: beside Rust, and beside its baseline if it has one."""
        ours, theirs = (mean([one["chain"] for one in run.rounds(side)]) for side in ("blood", "rust"))
        return ours <= GOAL * theirs and (not goal_ms(row) or ours <= goal_ms(row) * 1e6)

    for name, what, rust, blood, met in (
            ("map_pan_cold_p50", "Rust takes 5 ms seven times and 300 once, Blood 3 each time", (5, "inputs=8,7,60"), (3,), False),
            ("dashboard_seek_warm_p50", "Blood is nearly free at one input of three, and with the cache emptied takes 1.1 times the goal at the others", (100,), (0.05, "inputs=3,1,47"), False),
            ("dashboard_storm_seek_near_p50", "Blood is nearly free at 42 inputs of 125, and with the cache emptied takes 1.1 times the goal at the others", (120,), (0.05, "inputs=125,42,60"), False),
            ("map_pan_warm_p50", "Blood takes 0.6 ms seven times and 15 once, Rust 15 seven times and 45 once", (15, "inputs=8,7,3"), (0.6, "inputs=8,7,25"), True),
            ("dashboard_seek_warm_p50", "Blood takes a quarter of the goal at two inputs of three and five times the goal at the last", (100,), (1.1, "inputs=3,2,20"), True),
            ("dashboard_storm_seek_near_p50", "Blood takes a quarter of the goal at 84 inputs of 125 and five times the goal at the others", (120,), (1.4, "inputs=125,84,20"), True)):
        row = row_named(name)
        said = judged("the median", COUNTS if met else NOT_MET, name, program(*rust), program(*blood), "--starts", 5, told=f"{name}, {what}")
        check(f"{name}, {what}: that the mean would have said {'NOT met' if met else 'MET'}", float(all(by_the_mean(row, Run(kept(f"the medianpair{at}"))) for at in range(3)) is not met), 1, 0)
        check(f"{name}, {what}: that it is {BY_THE_MEDIAN}", float(BY_THE_MEDIAN in said and f"{name}: {'MET' if met else 'NOT met'};" in said), 1, 0)
    told = paired("half", program(60), program(1, "inputs=8,4,20"), "--pairs", 0, row="map_pan_cold_p50")[2]
    check("eight inputs, four at 1 ms and four at 20, a tenth of it on the card: the fourth of them counts as in measure.rs, ms", told["length_blood"][0] / 1e6, 1.1, 0.01)
    told = paired("jumps", program(5, "jumps=0.25,10"), program(1), "--pairs", 0, row="dashboard_play_frame_p50")[2]
    check("frames of which Rust draws a quarter in ten times the time, each time others, and Blood each in a fifth of the usual: the ratio", told["ratio"], 0.2, 0.004)


def prove_gate(check):
    """The table of gate.py over made-up runs: what it plans, what it finds there already and what it says of a row."""
    import gate
    import pace
    row = row_named("dashboard_page_switch_cold")
    with tempfile.TemporaryDirectory() as folder:
        for name in ("rust.exe", "blood.exe"):
            (Path(folder) / name).write_bytes(name.encode())
        options = argparse.Namespace(rust=f"{folder}/rust.exe", blood=f"{folder}/blood.exe", recording="r.battleplan", blood_recording=None, game="g", user="u", out=folder, rows=None, processes=None, runs=3, starts=None, chip=None, eight_cores=False, no_old=True, table=True)
        rows = gate.rows_asked(options)
        check("lines of the table: the rows, and what stands beside nine of them", len(rows), 59 + 9, 0)
        planned = gate.plan(options, rows)
        check("runs that a whole pass makes: three on four cores for each of eleven processes", len(planned), 3 * 11, 0)
        check("rows that are done in each of the three: all but the nine that are judged on others' rounds", sum(len(one.rows) for one in planned), 3 * (len(rows) - 9), 0)
        options.eight_cores = True
        eight = gate.plan(options, rows)
        check("the run on eight cores: the ten rows of the baseline that take longest, and no other run", float({name for one in eight for name in one.rows} == {
            "recording_first_open", "map_load_cold", "map_drag_settle", "map_load_repeat", "map_storm_used_change", "export_preview_scrub_cold_p50", "dashboard_drag_settle", "map_seek_cold_p50", "map_storm_seek_far_p50", "dashboard_seek_cold_p50",
        } and {one.purpose for one in eight} == {"eight"}), 1, 0)
        options.eight_cores = False
        check("the runs of one process lie apart: how many of others lie between its first two", [one.process for one in planned].index(planned[0].process, 1) - 1, 11 - 1, 0)
        uneven, unlike = [], []
        for one in planned[:11]:
            asked = [pace.read_words(gate.words_of(options, one, name)) for name in one.rows]
            for each in asked:
                pace.for_the_row(each, pace.MOST_PAIRS)
                turns = [pace.part_of(each, pair) for pair in range(each.pairs or pace.whole_pairs(each, pace.LEAST_PAIRS))]
                uneven += [each.row] if pace_judge.uneven(each.inputs, turns) else []
            unlike += [one.process] if len({(each.starts, each.cores, each.threads, each.clock, each.rust_beside) for each in asked}) > 1 else []
        check("rows whose turns, as gate.py asks for them, do not do every input equally often", len(uneven), 0, 0)
        check("processes whose rows, as gate.py asks for them, cannot share their starts", len(unlike), 0, 0)
        options.processes = ["export"]
        check("the rows of one process alone", float([one["name"] for one in gate.rows_asked(options)] == [one["name"] for one in rows if one["process"] == "export"] and len(gate.rows_asked(options)) == 3), 1, 0)
        options.processes = ["no such"]
        with contextlib.suppress(Failed):
            gate.rows_asked(options)
            check("a process that no row has is refused", 0, 1, 0)
        options.processes = None
        nothing = gate.lines(options, [row])[0]
        check("a row without a run: that it is open and has no figures but its goal", float(nothing.verdict == "open" and [name for name, value in nothing.figures.items() if value is not None] == ["goal ms"]), 1, 0)
        for at, purpose in enumerate(("four", "four", "emptied", "eight")):
            lines = made_up(row=row["name"], operation=row["number"], recording=next(iter(row["recordings"])), clock="chain", rust_ms=row["baseline_ms"] * 0.8, past=0.9, emptied=purpose == "emptied", cores=8 if purpose == "eight" else CORES,
                            began=f"2026-01-01 1{at}:00:00", ended=None if purpose == "eight" else f"2026-01-01 1{at}:10:00", programs={"blood": "b"})
            raw = gate.raw_of(options, row, purpose, at % 2 if purpose == "four" else 0)
            raw.parent.mkdir(parents=True, exist_ok=True)
            raw.write_text("".join(json.dumps(line) + "\n" for line in lines), encoding="utf-8")
        check("a pass that goes on: runs of the row that are left when its three are there", len(gate.plan(options, [row])), 0, 0)
        second = gate.raw_of(options, row, "four", 1)
        whole = second.read_text(encoding="utf-8")
        second.write_text(whole[:whole.rindex('{"ended"')], encoding="utf-8")
        check("a pass that goes on: runs of the row that are left, the one that was broken off", float([(one.purpose, one.at) for one in gate.plan(options, [row])] == [("four", 1)]), 1, 0)
        second.write_text(whole, encoding="utf-8")
        line = gate.lines(options, [row])[0]
        check("a row with three right runs: that it is met", float(line.verdict == "met"), 1, 0)
        check("a row with three right runs: how many times as fast at least", line.figures["times"], 12.45, 0.1)
        check("a row with three right runs: Blood's length, ms", line.figures["Blood ms"], 0.08 * 0.8 * row["baseline_ms"], 0.02)
        check("a row with three right runs: that eight cores and the old way are not told", float(line.figures.get("Blood 8 cores") is None and line.figures["old Rust"] is None), 1, 0)
        storm, every, both = row_named("dashboard_storm_page_p95"), row_named("dashboard_storm_change"), []
        # What is found in the rounds of a kind counts for the rows that are judged on them, behind the 125 near seeks and the 84 far ones where these come first.
        gate.once = lambda options, side, rows, *more: both.append(side) or {one["name"]: [f"{at}{side * (one['name'] == 'dashboard_storm_page_p50' and at in (3, 4, 9))}" for at in range(one["inputs"])] for one in rows}
        with contextlib.redirect_stdout(io.StringIO()):
            for _ in range(2):
                gate.unlike(options, gate.with_rounds([row, storm, every]), {})
        apart = [gate.kept_of(options, one, "said") for one in (row, storm, every)]
        check("two apps that say something else to three of 91 inputs of a storm: the inputs, and that they are asked once", float(apart == [[], [3, 4, 9], [212, 213, 218]] and both == ["rust", "blood"]), 1, 0)
        check("two apps that say something else: that the table names the inputs", float("3 of 91 inputs (3 to 4, 9)" in " ".join(gate.lines(options, [storm])[0].reasons)), 1, 0)


def prove_clocks(check, program, with_card):
    def least(rounds, clock="thread"):
        return min(one[clock] for one in rounds)

    def known(kind, warm=1, count=60, **more):
        rounds, memory = program.turn(kind, 0, warm, count, what="known", **more)
        return [lengths(one, CORES) for one in rounds], memory

    def unsaid(rounds):
        return sum(one["untold"] > pace_judge.UNTOLD_US * 1000 for one in rounds)

    check("processors it was given", program.processors, 2 * CORES, 0)
    said, _ = program.turn(1004, 0, 1, 5, marks=1)
    check("what a program says: stages, answer, hours behind, card", sum((len(one["stages"]), one["answer"], one["behind"], one["card"]) == (3, SAID, (at + 1) % 3, 6000.0) for at, one in enumerate(said)), 5, 0)
    check("what a program says: two sends and the card's time for both", sum((one["sent"], one["cards"]) == (2, 2) for one in said), 5, 0)
    check("what a program says: the card's time that the frame waited for, us", median([one["awaited"] for one in said]) / 1000, 1.0, 0)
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
    check("three stages, the waits among them told of: rounds of 100 in which more than 20 us are untold", unsaid(side), 0, 1)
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
    check("one unit handed to a helper and not told of: untold in every round, units at least", float(min(each["untold"] for each in handed) > 0.9 * unit), 1, 0)
    for kind, what, units, count in ((OTHERS_WORK_ON, "one unit while a helper does three that nobody waits for", 1, 40), (OTHERS_WORK_ASIDE, "one unit and a wait for another, while a helper does three aside", 2, 40),
                                     (SIDE_BY_SIDE, "one unit beside a helper's two, and it says so", 2, 40), (HANDED_UNSAID, "one unit beside a helper's two, and it does not say so", 3, 40),
                                     (HANDED_TWICE, "one unit between handing over one and handing over another", 2, 40), (WAITS_TWICE, "one unit and two waits for one each", 3, 40)):
        rounds = known(kind, count=count, marks=1)[0]
        check(f"{what}: units at best", least(rounds, "chain") / unit, units, 0.05 * units)
        check(f"{what}: units at the median", median([each["chain"] for each in rounds]) / unit, units, 0.15 * units)
        check(f"{what}: rounds of {count} in which more than 20 us are untold", unsaid(rounds), 0, 1)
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
    check("3 ms that nobody told of: untold in every round, at least 2.9 ms", float(min(each["untold"] for each in waits) > 2.9e6), 1, 0)
    check("work without a wait, however long others kept it from working: time that is untold in 60 rounds of one unit and 20 of thirty, us",
          sum(each["untold"] for each in (*known(ONE, marks=1)[0], *known(LONG_WORK, count=20, marks=1)[0])) / 1000, 0, 0)
    for kind, what in ((LOCKED_OUT, "a lock that a helper holds for a twentieth of a unit"), (WAITS_LOCKED_OUT, "the same before a wait that is told of")):
        locked, _ = known(kind, count=60, marks=1)
        check(f"{what}: rounds of 60 in which a wait of more than 20 us is untold", unsaid(locked), 60, 3)
    after, _ = known(SIDE_BY_SIDE, count=20, extra_ns=20e6, marks=1)
    check("a wait that is told of, then 20 ms of work: rounds of 20 in which more than 20 us are untold", unsaid(after), 0, 1)
    between, _ = known(WAITS_BETWEEN, count=20, marks=1)
    check("a wait and a mark behind each round: stages in all rounds", sum(len(each["stages"]) for each in between), 20, 0)
    on, _ = known(HELPS_THE_HELPER, count=60, marks=1)
    check("one unit, a helper's two and then another's one: units of the chain at best", least(on, "chain") / unit, 3, 0.15)
    check("one unit, a helper's two and then another's one: units with what the wait took longer, at best", min(each["chain"] + each["longer"] for each in on) / unit, 4, 0.2)
    for kind, what, units, passed, awaited in ((CARD_COMES_AFTER, "the same and a unit on the card behind the clock", 4, 5, 0), (CARD_IS_AWAITED, "one unit and a wait for a unit on the card", 2, 2, 1)):
        rounds, _ = known(kind, count=60, marks=1)
        check(f"{what}: units of the card that the frame waited for", rounds[0]["awaited"] / unit, awaited, 0.1)
        check(f"{what}: units of the chain at best", least(rounds, "chain") / unit, units, 0.2)
        check(f"{what}: units with what the wait took longer, at best", min(each["chain"] + each["longer"] for each in rounds) / unit, passed, 0.25)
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


def prove_refusal(check, command):
    """A helper that says `wait` and `mark` ends the program while its rounds are counted, and nothing happens while they aren't."""
    program = Program(command, 2 * CORES).ready()
    try:
        check("two units while a helper waits and marks, and nobody counts: rounds that come back", len(program.turn(OTHERS_MARK, 0, 1, 20, what="known")[0]), 20, 0)
        program.turn(OTHERS_MARK, 0, 1, 20, what="known", marks=1)
        ended = "it went on"
    except Failed as failed:
        ended = str(failed)
    finally:
        program.end()
    check("two units while a helper waits and marks, and the rounds are counted: that the program ends with 3", float(ended.endswith("ended with 3")), 1, 0)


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
    prove_gate(check)
    if command:
        program = Program(command, 2 * CORES).ready()
        try:
            prove_clocks(check, program, with_card)
        finally:
            program.end()
        prove_refusal(check, command)
    elif with_card:
        raise Failed("--card needs a program")
    print(f"  {len(done)} checks: the harness counts right" if not faults else f"  THE HARNESS IS WRONG in {len(faults)} of {len(done)} checks: " + "; ".join(faults))
    return FOR_NOTHING if faults else 0
