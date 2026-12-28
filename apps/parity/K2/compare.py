"""What the workers of the collector say, by Blood and by Rust.

    python compare.py RUST OURS OUT [--game EXE] [--trace TRACE] [--captures N] [--damaged N] [--rate N] [--seeds N] [--steps N] KIND ..

RUST and OURS are the two programs (`reference.py` says how the first is made), OUT a new folder for what they write. KIND is walk
(battles, words, fixed numbers and content over a recorded day), made (battles), owners, balance, roster, commands or facts. The Rust program makes the
made-up games and answers them, ours reads them. Every line must be the same,
but that a made-up game with several damaged words may be refused for another of them, or by us alone."""
import argparse
import concurrent.futures
import itertools
import os
from pathlib import Path
import subprocess
import sys


def start(program, *words):
    before = [] if os.name == "nt" else ["wine"]
    done = subprocess.run([*before, str(Path(program).resolve()), *map(str, words)], capture_output=True, text=True, errors="replace")
    if done.returncode:
        raise SystemExit(f"{program} {words[0]} ended with {done.returncode}: {(done.stderr or done.stdout)[-1500:]}")
    return "".join(line for line in done.stderr.splitlines(True) if line.startswith("behind the gate"))


def in_order(rows):
    """Those who leave at one moment stand in the order of a table of hashes in Rust, which means nothing."""
    at = 0
    while at < len(rows):
        end = at
        while end < len(rows) and rows[end].startswith(" left ") and rows[end].split()[2] == rows[at].split()[-1]:
            end += 1
        rows[at:end] = sorted(rows[at:end])
        at = max(end, at + 1)
    return rows


def level(left, right, stricter):
    """Tables of unequal length, so that a row too many moves nothing behind it. In a damaged game ours may refuse a table that Rust still reads: `stricter` gets its name."""
    def tables(rows):
        out = []
        for row in rows:
            if row.startswith(" ") and out:
                out[-1].append(row)
            else:
                out.append([row])
        return out
    both, damaged = ([], []), False
    for one, other in itertools.zip_longest(tables(left), tables(right), fillvalue=[]):
        if one and one[0].startswith("seed "):
            damaged = not one[0].endswith(".0")
        if (damaged and one and other
                and " unavailable " in other[0] and " unavailable " not in one[0]
                and one[0].split(" ", 1)[0] == other[0].split(" ", 1)[0]):
            stricter.append(other[0])
            one = other
        for side, rows, least in ((both[0], one, len(other)), (both[1], other, len(one))):
            side.extend(rows + ["(nothing)"] * (least - len(rows)))
    return both


SETTLED = {"family portrait_changes ": "family portrait_changes CharacterPortraits", "family map_events MapEvents": "family map_events "}


def judge(kind, asked):
    case, rust, ours = (asked.out / f"{kind}.{end}" for end in ("case", "rust", "ours"))
    if kind == "walk":
        words = [asked.game, asked.trace, asked.captures, asked.damaged, asked.rate]
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            for one in [pool.submit(start, asked.rust, kind, *words, rust), pool.submit(start, asked.ours, kind, *words, ours)]:
                print(one.result(), end="")
    else:
        game = [asked.game] if kind == "commands" else []
        size = {"made": [asked.seeds, asked.damaged, asked.rate], "owners": [asked.seeds, asked.steps], "balance": [asked.seeds, asked.steps], "commands": [asked.seeds, asked.steps], "roster": [asked.seeds], "facts": [asked.seeds]}[kind]
        start(asked.rust, kind, *([asked.game] if kind == "facts" else game), *size, case, rust)
        start(asked.ours, kind, *game, case, ours)
    left, right = (one.read_text(encoding="utf-8", errors="replace").rstrip("\n").split("\n") for one in (rust, ours))
    if kind == "commands":
        left, right = in_order(left), in_order(right)
    differ, shown, near, other_words, settled = 0, 0, "", 0, 0
    counts, plain = {}, lambda word: word if word.replace("_", "").isalpha() else "line"
    stricter = []
    if kind in ("walk", "made"):
        left, right = level(left, right, stricter)
    for one, other in itertools.zip_longest(left, right, fillvalue="(nothing)"):
        if one.startswith(("seed ", "hour ")):
            near = one
        first = one.split(" ")[0] or "row"
        counts[plain(first)] = counts.get(plain(first), 0) + 1
        if one != other and kind == "made" and not near.endswith(".0") and " unavailable " in one and " unavailable " in other and one.split(" unavailable ")[0] == other.split(" unavailable ")[0]:
            other_words += 1
        elif one != other and SETTLED.get(one) == other:
            settled += 1
        elif one != other:
            differ += 1
            if shown < asked.show:
                shown += 1
                print(f"{kind}, {near}:\n    rust {one[:asked.width]}\n    ours {other[:asked.width]}")
    said = ", ".join(f"{count} {name}" for name, count in sorted(counts.items(), key=lambda pair: -pair[1])[:14])
    print(f"{kind}: {len(left)} lines ({said}). Lines that differ: {differ}" + (f"; {other_words} refusals of damaged games in other words, {len(stricter)} tables of them refused that Rust still reads" if other_words or stricter else "") + (f"; {settled} settled otherwise" if settled else ""))
    return differ + (left == [""])


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    for name in ("rust", "ours"):
        parser.add_argument(name)
    parser.add_argument("out", type=Path)
    parser.add_argument("kinds", nargs="+")
    parser.add_argument("--game")
    parser.add_argument("--trace")
    for name, number in (("captures", 25), ("damaged", 0), ("rate", 20000), ("seeds", 60), ("steps", 200), ("show", 5), ("width", 400)):
        parser.add_argument(f"--{name}", type=int, default=number)
    asked = parser.parse_args()
    asked.out.mkdir(parents=True)
    sys.exit(1 if sum(judge(kind, asked) for kind in asked.kinds) else 0)


if __name__ == "__main__":
    main()
