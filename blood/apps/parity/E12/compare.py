"""Compares unit E12 with the Rust crates (Python 3.11+): what every reader of `engine.production` answers over a recorded run
of the game, over the same memory with changed and missing words, and over the last hour with made-up additions.

    python tools/boat.py build --release -p trace-replay --example e12 --out OUT    (in a checkout of blood/E12-reference)
    python blood/apps/parity/E12/compare.py OUT GAME_FILE TRACE CAPTURES [--seeds N] [--rate N] [--made-seeds N] [--ship]

The checkout of blood/E12-reference holds `production.rs` as an example of the crate trace-replay. OUT has its program `e12.exe`
and gets ours and both sides' answers. GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the
recorder of unit Z6 and CAPTURES how many of its hours are compared. With `--made-seeds` the last hour is compared again with
objects that no recorded run holds, whole and that many times damaged. `--ship` builds our side as it is shipped, `--built` takes
one that is built already, `--only rust|blood` runs one side.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[3]
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("game")
options.add_argument("trace")
options.add_argument("captures")
options.add_argument("--rust", type=Path, help="the Rust side, OUT/e12.exe if left out")
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--made-seeds")
options.add_argument("--made-rate", default="50")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path)
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
made = out / "made.words"
HEADS = ("hour", "seed", "plant")


def tag(line):
    found = re.match(rb"[a-z ]*?(?= [-!x0-9\[]|$)", line)
    return found.group().decode() if found else line[:15].decode("utf-8", "replace")


def sections(side):
    found = []
    for line in (out / f"production.{side}").read_bytes().split(b"\n")[:-1]:
        if line.split(b" ", 1)[0].decode() in HEADS:
            found.append([])
        found[-1].append(line)
    return found


def places(want, got):
    """Where two lists differ. Behind a place the next three lines that are the same again are looked for close by."""
    i = j = 0
    while i < len(want) or j < len(got):
        if want[i:i + 1] == got[j:j + 1]:
            i, j = i + 1, j + 1
            continue
        near = min(400, len(want) - i + len(got) - j)
        end = (0, len(want) - i, len(got) - j)
        _, a, b = min(((a + b, a, b) for a in range(near) for b in range(near - a) if a + b and want[i + a:i + a + 3] == got[j + b:j + b + 3] != []), default=end)
        yield want[i:i + a], got[j:j + b]
        i, j = i + a, j + b


def agree():
    """Whether both sides wrote the same lines. Where two things are broken each side may name another one first: that is
    counted by itself."""
    want, got = sections("rust"), sections("blood")
    kinds, lines, others = {}, 0, {}
    counts = {"changed": 0, "missing": 0, "reason": 0}
    if len(want) != len(got):
        print(f"rust has {len(want)} hours, seeds and plants, blood {len(got)}")
        counts["changed"] += 1
    for one, two in zip(want, got):
        lines += len(one)
        for line in one:
            kinds[tag(line)] = kinds.get(tag(line), 0) + 1
        if one == two:
            continue
        head = one[0].decode()
        found = [*places(one, two)]
        if len(found) > 1:
            found = [(a, b) for a, b in found if tag((a or b)[0]) != "lines"]
        for a, b in found:
            if len(a) == len(b) and all(b"!" in x and b"!" in y and tag(x) == tag(y) for x, y in zip(a, b) if x != y):
                counts["reason"] += 1
                kind = "another reason"
            else:
                kind = "changed"
                counts[kind] += 1
            name = f"{kind}: {tag((a or b)[0])}"
            others[name] = others.get(name, 0) + 1
            if others[name] > 2:
                continue
            print(f"  {name}, {head}")
            for side, some in (("rust ", a), ("blood", b)):
                for line in some[:3]:
                    print(f"    {side} {line[:300].decode('utf-8', 'replace')}")
    print(" ".join(f"{kind}:{count}" for kind, count in sorted(kinds.items())))
    if others:
        print(others)
    print(f"{lines} lines of {len(want)} hours, damaged hours and plants. Places that differ: {counts['changed']}; refused by both, with another reason: {counts['reason']}")
    return counts["changed"] == 0


def run(program, side):
    (out / f"production.{side}").unlink(missing_ok=True)
    own = {name: str(out / "own") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
    words = made.as_posix() if options.made_seeds else "-"
    arguments = [options.game, options.trace, options.captures, options.seeds, options.rate, options.made_seeds or "0", options.made_rate, words, (out / f"production.{side}").as_posix()]
    said = subprocess.run([str(program), *arguments], stderr=subprocess.PIPE, env=os.environ | own)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


ours = options.built or out / "parity_e12.exe"
if not options.built and (options.only != "rust" or options.made_seeds):
    subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e12.main", *([] if options.ship else ["--dev"]), "-o", str(ours)], check=True, cwd=root)
if options.made_seeds:
    subprocess.run([str(ours), "plant", options.game, options.trace, options.captures, made.as_posix()], check=True)
if options.only != "blood":
    run(options.rust or out / "e12.exe", "rust")
if options.only != "rust":
    run(ours, "blood")
if not options.only:
    sys.exit(not agree())
