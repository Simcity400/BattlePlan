"""What an hour tells of a table, a walk of the game's memory and what may be carried, by the collector of Blood and by Rust's.

    python compare.py RUST OURS OUT --rows FOLDER [--first N] [--seeds N] [--hours N]      what an hour tells
    python compare.py RUST OURS OUT --game EXE --trace TRACE --captures N [--damaged N] [--rate N]    raw reads
    python compare.py RUST OURS OUT --looks N [--seeds N]                                  what may be carried
    python compare.py RUST OURS OUT --spreads N                                            how durations are spread
    python compare.py RUST OURS OUT --words EXE                                            which fixed keywords are proven
    python compare.py RUST OURS OUT --rounds N                                             what it costs, both in turn

RUST and OURS are the two programs (`reference.py` says how the first is made), OUT a new folder for what they write.

What the recording holds after each hour must be the same on both sides, and so must every word of a refusal. How much is told may
differ in one direction: Blood may tell fewer rows or say `same` where Rust tells rows again, never the other way round. In the third
kind a value that was touched must not be carried by us, and what Rust carries we carry unless nobody can vouch for it; and the list of
touches has just those that were touched, or nobody vouches for it. The others are the same text."""
import argparse
import concurrent.futures
import os
from pathlib import Path
import re
import subprocess
import sys

WAYS = {"0": "whole rows", "1": "rows with a record of their source", "2": "columns", "3": "owners", "4": "keys", "5": "ranges"}


def start(program, *words):
    before = [] if os.name == "nt" else ["wine"]
    return subprocess.run([*before, str(Path(program).resolve()), *map(str, words)], capture_output=True, text=True, errors="replace")


def must(done, name):
    if done.returncode:
        sys.exit(f"{name} ended with {done.returncode}: {(done.stderr or done.stdout)[-1500:]}")


def rows_told(words):
    found = re.fullmatch(r"changed (\d+) gone (\d+)", words)
    return int(found[1]) if found else None


def judge_line(rust, ours):
    """None, or why the two lines don't belong together."""
    if rust == ours:
        return None
    if " | " not in rust or " | " not in ours:
        return "another line"
    (told, held), (our_told, our_held) = rust.split(" | "), ours.split(" | ")
    if held != our_held:
        return "the recording holds something else"
    (at, words), (our_at, our_words) = [re.fullmatch(r"(\S+ \S+) (.*)", one).groups() for one in (told, our_told)]
    if at != our_at:
        return "another hour"
    changed, our_changed = rows_told(words), rows_told(our_words)
    if our_words == "same" and (changed is not None or words.startswith("whole ")):
        return None
    if our_changed is not None and (changed is not None and our_changed <= changed or words.startswith("whole ") and our_changed <= int(words[6:])):
        return None
    return "more is told" if changed is not None or words == "same" else "other words"


def tell(asked):
    folder = asked.out / "tell"
    folder.mkdir()
    must(start(asked.rust, "tell", asked.rows, folder, asked.first, asked.seeds, asked.hours), "the Rust program")
    cases = sorted(folder.glob("*.case"))
    if not cases:
        sys.exit("the Rust program made no case")
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        ended = list(pool.map(lambda case: start(asked.ours, "tell", case, case.with_suffix(".ours")), cases))
    differ = lines = unread = 0
    for case, done in zip(cases, ended):
        rust = case.with_suffix(".rust").read_text().splitlines()
        if done.returncode:
            print(f"{case.stem}: ours ended with {done.returncode}: {(done.stderr or done.stdout)[-300:]}")
            differ += 1
            continue
        ours = case.with_suffix(".ours").read_text().splitlines()
        fewer = same = here = 0
        seed, shown, sick = "", 0, False
        for at in range(max(len(rust), len(ours))):
            left, right = rust[at] if at < len(rust) else "(nothing)", ours[at] if at < len(ours) else "(nothing)"
            if left.startswith("seed "):
                seed, sick = left, False
            lines += " | " in left
            unread += " not read |" in left
            same += left == right
            fewer += left != right
            if (why := judge_line(left, right)) and not sick:
                here, sick = here + 1, True
                if shown < 3:
                    shown += 1
                    print(f"{case.stem} {seed}, {why}:\n    rust {left}\n    ours {right}")
        differ += here
        table, way = case.stem.rsplit("-", 1)
        print(f"{table}, {WAYS[way]}: {same + fewer} lines, {fewer} of them tell less than Rust's, {here} seeds differ")
    print(f"{lines} hours of {len(cases)} tables, {unread} of them without a look at the table. Places that differ: {differ}")
    return differ + (not unread)


def texts(rust, ours, what):
    left, right = rust.read_text().splitlines(), ours.read_text().splitlines()
    differ = [at for at in range(max(len(left), len(right))) if at >= len(left) or at >= len(right) or left[at] != right[at]]
    for at in differ[:5]:
        print(f"line {at + 1}:\n    rust {left[at][:300] if at < len(left) else '(nothing)'}\n    ours {right[at][:300] if at < len(right) else '(nothing)'}")
    print(f"{len(left)} lines of {what}. Places that differ: {len(differ)}")
    return len(differ) + (not left)


def walk(asked):
    rust, ours = asked.out / "walk.rust", asked.out / "walk.ours"
    words = [asked.game, asked.trace, asked.captures, asked.damaged, asked.rate]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        both = [pool.submit(start, asked.rust, "walk", *words, rust), pool.submit(start, asked.ours, "walk", *words, ours)]
        for done, name in zip(both, ("the Rust program", "our program")):
            must(done.result(), name)
    return texts(rust, ours, "raw reads")


def watch(asked):
    case, rust, ours = asked.out / "watch.case", asked.out / "watch.rust", asked.out / "watch.ours"
    must(start(asked.rust, "watch", asked.seeds, asked.looks, case, rust), "the Rust program")
    must(start(asked.ours, "watch", case, ours), "our program")
    left, right = rust.read_text().splitlines(), ours.read_text().splitlines()
    counts, differ, lists = {}, abs(len(left) - len(right)), dict.fromkeys(("same", "crowded", "old", "nobody", "wrong", "rust", "names"), 0)
    for at, (one, other) in enumerate(zip(left, right)):
        (letters, last, some, listed), (our_letters, our_last, our_some) = one.split(" | "), other.split(" | ")
        why = [] if len(letters) == len(our_letters) else ["another number of questions"]
        for pair in zip(letters, our_letters):
            counts[pair] = counts.get(pair, 0) + 1
            if pair[1] in "!r" or (pair[0] == "t") != (pair[1] == "t") and pair[0] != "!":
                why.append(f"Rust {NAMES[pair[0]]}, Blood {NAMES[pair[1]]}")
        for truth, ours, is_last in ((last, our_last, True), (some, our_some, False)):
            kind = judge_list(truth, ours, is_last)
            lists[kind] += 1
            if kind == "wrong":
                why.append(f"touched were {truth}, listed are {ours}")
        if listed != "-":
            names, strange = map(int, listed.split())
            lists["rust"] += 1
            lists["names"] += names
            if strange:
                why.append(f"Rust lists {strange} that this comparison didn't touch")
            if our_last == "*" and not last.startswith("~"):
                why.append("Rust vouches for its list and Blood doesn't")
        differ += bool(why)
        if why and differ < 6:
            print(f"look {at + 1}, {why[0]}:\n    rust {one[:300]}\n    ours {other[:300]}")
    for (one, other), count in sorted(counts.items(), key=lambda pair: -pair[1]):
        print(f"{count:9} values: Rust {NAMES[one]}, Blood {NAMES[other]}")
    print(f"{lists['same']:9} lists name just those that were touched; Rust vouched for {lists['rust']} lists of its own, with {lists['names']} names")
    print(f"{lists['nobody']:9} lists nobody vouches for, as it must be; besides {lists['crowded']} after more touches than there was room for, and {lists['old']} from before touches that are forgotten")
    print(f"{len(left)} looks. Looks that differ: {differ}")
    return differ + (not left or not lists["same"] or not lists["rust"])


NAMES = {"s": "carried", "r": "read again though nothing touched it", "t": "touched and read", "!": "carried though it was touched", "u": "read again because nobody vouched"}


def judge_list(truth, ours, is_last):
    """`~` before the truth: in one of these looks more were touched than there may have been room for."""
    if truth == "*":
        return "nobody" if ours == "*" else "wrong"
    if ours == "*":
        return "crowded" if truth.startswith("~") else "wrong" if is_last else "old"
    return "same" if ours == truth.lstrip("~") else "wrong"


def spreads(asked):
    case, rust, ours = asked.out / "spread.case", asked.out / "spread.rust", asked.out / "spread.ours"
    must(start(asked.rust, "spread", asked.spreads, case, rust), "the Rust program")
    must(start(asked.ours, "spread", case, ours), "our program")
    return texts(rust, ours, "spreads")


def words(asked):
    rust, ours = asked.out / "words.rust", asked.out / "words.ours"
    must(start(asked.rust, "words", asked.words, rust), "the Rust program")
    must(start(asked.ours, "words", asked.words, ours), "our program")
    return texts(rust, ours, "fixed keywords")


def cost(asked):
    """Each program tells the middle of 41 turns, and the first. The two run in turn, so a round's ratio is of the same minute. Rust does a part of
    the work that ours does in one place elsewhere: the encoder keeps and compares the rows that a unit has told, and a plan runs the last path
    again. Its figure with that part counts, the one without it is only shown."""
    sides = {"rust": asked.rust, "ours": asked.ours}
    read = {side: [] for side in sides}
    for at in range(asked.rounds):
        for side in list(sides)[::1 if at % 2 else -1]:
            out = asked.out / f"{side}{at}.txt"
            must(start(sides[side], "cost", out), side)
            read[side].append({name: list(map(float, numbers)) for name, *numbers in (line.split("\t") for line in out.read_text().splitlines())})
    middle = lambda numbers: sorted(numbers)[len(numbers) // 2]
    slower = 0
    for name in read["rust"][0]:
        mine = name.removeprefix("with the encoder: ").removeprefix("without a plan: ")
        pairs = [(ours[mine], rust[name]) for ours, rust in zip(read["ours"], read["rust"])]
        ratios = sorted(ours[0] / max(rust[0], 0.001) for ours, rust in pairs)
        counts = not name.startswith("without") and "with the encoder: " + name not in read["rust"][0]
        slower += counts and ratios[len(ratios) // 2] > 1
        print(f"{'  ' if counts else '- '}{name:52} ours {middle([ours[0] for ours, _ in pairs]):12,.1f} ns, Rust {middle([rust[0] for _, rust in pairs]):12,.1f}, {middle(ratios):6.3f} [{ratios[0]:.3f}, {ratios[-1]:.3f}]"
              f"  first {middle([ours[1] for ours, _ in pairs]):,.0f} / {middle([rust[1] for _, rust in pairs]):,.0f}  {pairs[0][0][2]:.0f} allocations")
    print(f"{asked.rounds} rounds. Slower than Rust: {slower}")
    return slower


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("rust")
    parser.add_argument("ours")
    parser.add_argument("out", type=Path)
    parser.add_argument("--rows")
    parser.add_argument("--game")
    parser.add_argument("--trace")
    parser.add_argument("--captures", type=int, default=25)
    parser.add_argument("--damaged", type=int, default=0)
    parser.add_argument("--rate", type=int, default=20000)
    parser.add_argument("--looks", type=int)
    parser.add_argument("--seeds", type=int, default=60)
    parser.add_argument("--first", type=int, default=0)
    parser.add_argument("--hours", type=int, default=60)
    parser.add_argument("--spreads", type=int)
    parser.add_argument("--words")
    parser.add_argument("--rounds", type=int)
    asked = parser.parse_args()
    asked.out.mkdir(parents=True)
    kinds = [kind for kind, wanted in ((tell, asked.rows), (walk, asked.trace), (watch, asked.looks), (spreads, asked.spreads), (words, asked.words), (cost, asked.rounds)) if wanted]
    if not kinds:
        parser.error("say what to compare")
    sys.exit(1 if sum(kind(asked) for kind in kinds) else 0)


if __name__ == "__main__":
    main()
