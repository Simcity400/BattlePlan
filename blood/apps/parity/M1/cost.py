"""Measures what unit M1's work costs, the Rust app and ours in turn on one machine.

    python cost.py --rust m1.exe --blood parity_m1.exe --game GAME --stacks STACKS --work DIR KIND..

KIND: opening:STACK (each reader of the basis, first with empty caches and then with full ones), hours:STACK (the rules about an
hour; needs --recording, --hours and --names).
A line: microseconds in the Rust app, in ours, how many times faster ours is, and that number in the slowest and the fastest round.
Needs compare.py beside it, whose head says what to do when a program is ended because it stood still.
"""
import argparse
import os
from pathlib import Path
import shutil
import statistics
import struct
import subprocess
import sys

from compare import run

parser = argparse.ArgumentParser()
for name in ("rust", "blood", "game", "stacks", "work"):
    parser.add_argument(f"--{name}", required=True)
for name in ("recording", "hours", "names"):
    parser.add_argument(f"--{name}", default="")
parser.add_argument("--rounds", type=int, default=5)
parser.add_argument("kinds", nargs="+")
given = parser.parse_args()
work = Path(given.work)
work.mkdir(parents=True, exist_ok=True)
wine = [] if sys.platform == "win32" else ["wine"]
own = str((work / "own").absolute())


def lines_of(side, args, stack, cache, kept=None):
    out = work / f"cost.{side}"
    out.unlink(missing_ok=True)
    cache.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, LOCALAPPDATA=own, APPDATA=own, BATTLEPLAN_CACHE=own, WINEDEBUG="-all")
    env.pop("M1_CACHE", None)
    if kept:
        kept.mkdir(parents=True, exist_ok=True)
        env["M1_CACHE"] = str(kept)
    command = [*wine, given.rust if side == "rust" else given.blood, args[0], given.game, f"{given.stacks}/{stack}", str(cache), str(out), *args[1:]]
    run(command, env=env, stdout=subprocess.DEVNULL).check_returncode()
    data, at, found = out.read_bytes(), 0, []
    while at < len(data):
        length, = struct.unpack_from("<I", data, at)
        name = data[at + 4:at + 4 + length].decode()
        size, = struct.unpack_from("<Q", data, at + 4 + length)
        at += 12 + length
        if name == "refused":
            sys.exit(f"{side}: {data[at:at + size].decode()}")
        if name.startswith("cost"):
            found += [line.split("|") for line in data[at:at + size].decode().split("\n")]
        at += size
    return found


def table(title, rounds, what):
    print(f"== {title}")
    print(f"{'':44}{'Rust us':>12}{'ours us':>12}{'faster':>8}{'least':>8}{'most':>8}")
    for name in dict.fromkeys([*rounds[0][0], *rounds[0][1]]):
        if any(name not in side for pair in rounds for side in pair):
            for side, whose in enumerate(("Rust", "ours")):
                if name in rounds[0][side]:
                    print(f"{name:44}{whose} alone {statistics.median(pair[side][name][what] for pair in rounds):12.1f}")
            continue
        rust, ours = ([pair[side][name][what] for pair in rounds] for side in (0, 1))
        middle = f"{name:44}{statistics.median(rust):12.1f}{statistics.median(ours):12.1f}"
        if min(ours) <= 0:
            print(f"{middle}   too short for this clock")
            continue
        faster = [one / other for one, other in zip(rust, ours)]
        print(f"{middle}{statistics.median(rust) / statistics.median(ours):8.1f}{min(faster):8.1f}{max(faster):8.1f}")
    print(flush=True)


def rate_of(lines):
    return next(int(line[2]) / int(line[1]) for line in lines if line[0] == "ticks")


def opening(stack):
    together = {"colours": "provinces"}
    full, looked = {False: [], True: []}, []
    for turn in range(given.rounds):
        caches = {side: work / f"cache-{side}" for side in ("rust", "blood")}
        for folder in (*caches.values(), work / "kept"):
            shutil.rmtree(folder, ignore_errors=True)
        for filled in (False, True):
            lines = [lines_of(side, ["opening"], stack, caches[side], work / "kept" if side == "blood" else None) for side in ("rust", "blood")]
            rate, pair = rate_of(lines[0]), []
            for side in lines:
                sums = {}
                for name, ticks, spent, *_ in side:
                    if name != "ticks" and "," not in name:
                        held = sums.setdefault(together.get(name, name), [0, 0])
                        held[0] += int(ticks) * rate
                        held[1] += int(spent)
                sums["all but the mount"] = [sum(value[at] for name, value in sums.items() if not name.startswith("mount")) for at in (0, 1)]
                pair.append(sums)
            full[filled].append(pair)
            looked.append(lines)
    for filled, title in ((False, "empty caches"), (True, "full caches")):
        table(f"opening {stack}, {title}: time from first to last work", full[filled], 0)
        table(f"opening {stack}, {title}: processor time of all threads", full[filled], 1)
    in_turn(f"camera {stack}", looked, lambda line: "," in line[0])


def in_turn(title, answers, wanted):
    rounds, unlike = [], set()
    for lines in answers:
        rate, pair = rate_of(lines[0]), []
        for side, found in enumerate(lines):
            sums = {}
            for line in found:
                if line[0] != "ticks" and wanted(line):
                    name, numbers = "|".join(line[:-3 - side]), [int(own) for own in line[-3 - side:]]
                    sums[name] = [numbers[0] * rate, numbers[1] * rate, *numbers[2:]]
            pair.append(sums)
        unlike |= {f"{name}: {own[2]} and {pair[1][name][2]}" for name, own in pair[0].items() if name in pair[1] and own[2] != pair[1][name][2]}
        rounds.append(pair)
    table(f"{title}: shortest of fifteen", rounds, 1)
    table(f"{title}: the first time", rounds, 0)
    print("pieces of memory in ours:", ", ".join(f"{name} {own[3]}" for name, own in rounds[0][1].items()))
    print("answers that differ:", "; ".join(sorted(unlike)) or "none", flush=True)


for kind in given.kinds:
    kind, stack = kind.split(":")
    if kind == "opening":
        opening(stack)
    elif kind == "hours":
        args = ["cost", given.recording, given.hours]
        asked = (("rust", args), ("blood", [*args, given.names]))
        in_turn(f"hours {Path(given.recording).name}", [[lines_of(side, own, stack, work / f"cache-{side}") for side, own in asked] for turn in range(given.rounds)], lambda line: len(line) > 4)
