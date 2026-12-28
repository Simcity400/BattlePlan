"""Compares unit M11 with the Rust app's own code.

usage: compare.py RUST_ANSWERS BLOOD_ANSWERS [MOST]        two files of lines, as told below
       compare.py --run RUST BLOOD GAME USER WORK [AT/OF ..] [--steps N] [--show LINE]

RUST is the folder that reference.py fills, BLOOD our program (`blood build parity_m11.main`). For each part AT/OF of the windows the Rust
program writes a file .told with every picture, letter and shader it had and all it did to its windows, and its answers beside it; ours does
the same to its own windows. One line stands for each step: window|size|step what hash length. After one line of a window differs
the rest of that window may differ of the same cause, so the first of each window is shown.
"""
from collections import Counter
import os
from pathlib import Path
import subprocess
import sys


def lines(path):
    with open(path, encoding="utf-8", errors="replace") as file:
        return [line.rstrip("\n") for line in file]


def compare(rust, blood, most=12):
    theirs, ours = lines(rust), lines(blood)
    of = {}
    for line in ours:
        if "|" in line:
            head, _, rest = line.partition("|")
            size, _, rest = rest.partition("|")
            of.setdefault((head, size), []).append(rest)
    counts, first, differ, whole = Counter(), Counter(), 0, Counter()
    shown = 0
    where = {}
    for line in theirs:
        if "|" not in line:
            continue
        head, _, rest = line.partition("|")
        size, _, rest = rest.partition("|")
        at = where.get((head, size), 0)
        where[head, size] = at + 1
        what = rest.split(" ")[1]
        counts[what] += 1
        own = of.get((head, size), [])
        if at < len(own) and own[at] == rest:
            continue
        differ += 1
        whole[head, size] += 1
        if whole[head, size] == 1:
            first[what] += 1
            if shown < most:
                shown += 1
                print(f"{head}|{size}|{rest}   ours: {own[at] if at < len(own) else 'nothing'}")
    more = sum(max(0, len(own) - where.get(key, 0)) for key, own in of.items())
    odd = [line for line in ours if "|" not in line]
    print(f"{sum(counts.values())} lines of {len(where)} windows and sizes, {differ} differ in {len(whole)} of them, {more} of ours more, {len(odd)} odd {odd[:3]}")
    print("compared", dict(counts.most_common()))
    if first:
        print("the first that differs", dict(first.most_common()))
    return differ + more + len(odd)


def run(rust, blood, game, user, work, parts, steps, show):
    missed = 0
    for part in parts:
        out = Path(work) / f"{Path(user).name}-{part.replace('/', '-')}"
        env = dict(os.environ, LOCALAPPDATA=str(work), APPDATA=str(work), BATTLEPLAN_CACHE=str(work))
        tail = [show] if show else []
        subprocess.run([str(Path(rust) / "m11.exe"), game, user, f"{work}/cache", str(out), part, str(steps), *tail], check=True, env=env)
        subprocess.run([blood, game, user, f"{work}/cache-blood", f"{out}.told", f"{out}.blood", *tail], check=True, env=env)
        print(part)
        missed += compare(f"{out}.rust", f"{out}.blood")
    return missed


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[0] != "--run":
        sys.exit(1 if compare(args[0], args[1], int(args[2]) if len(args) > 2 else 12) else 0)
    named = {"--steps": "24", "--show": ""}
    for name in named:
        if name in args:
            at = args.index(name)
            named[name] = args[at + 1]
            del args[at:at + 2]
    rust, blood, game, user, work, *parts = args[1:]
    Path(work).mkdir(parents=True, exist_ok=True)
    sys.exit(1 if run(rust, blood, game, user, work, parts or ["0/1"], int(named["--steps"]), named["--show"]) else 0)
