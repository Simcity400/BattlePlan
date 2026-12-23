"""Compares unit E13 with the Rust crates (Python 3.11+): what every reader of `engine.research` and `engine.projects` answers
over a recorded run of the game, over the same memory with changed and missing words, and with objects that `made.rs` puts there.

    python blood/apps/parity/E13/reference.py CHECKOUT                       (a checkout of blood/Z6-recorder)
    python tools/boat.py build --release -p trace-replay --example research --out DIR      (in that checkout)
    python blood/apps/parity/E13/compare.py OUT GAME_FILE TRACE CAPTURES --rust DIR/research.exe [--seeds N] [--rate N] [--games N] [--ship]

GAME_FILE is the game's program, which is only read. TRACE is a packed trace of the recorder of unit Z6 and CAPTURES how many of
its hours are compared. OUT gets both sides' answers. `--built PROGRAM` is the Blood side when it is built already, `--ship`
builds it as it is shipped, `--only rust|blood` runs one side.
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
options.add_argument("what", nargs="+", help="GAME_FILE TRACE CAPTURES")
options.add_argument("--rust", type=Path, help="the finished Rust side")
options.add_argument("--seeds", default="0")
options.add_argument("--rate", default="20000")
options.add_argument("--games", default="0", help="how many made games, each the last hour with other objects in it")
options.add_argument("--ship", action="store_true")
options.add_argument("--only", choices=["rust", "blood"])
options.add_argument("--built", type=Path, help="the Blood side, built already")
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
def tag(line):
    return re.match(rb"[a-z ]*?(?= [-!x0-9]|$)", line).group().decode()


def sections(side):
    """The lines of each hour and of each seed."""
    found = []
    for line in (out / f"research.{side}").read_bytes().split(b"\n")[:-1]:
        if tag(line) in ("hour", "seed"):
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
        print(f"rust has {len(want)} hours and seeds, blood {len(got)}")
        counts["changed"] += 1
    for one, two in zip(want, got):
        lines += len(one)
        for line in one:
            kinds[tag(line)] = kinds.get(tag(line), 0) + 1
        if one == two:
            continue
        head = one[0].decode()
        for a, b in places(one, two):
            if len(a) == len(b) and all(b"!" in x and b"!" in y and tag(x) == tag(y) for x, y in zip(a, b) if x != y):
                counts["reason"] += 1
                kind = "another reason"
            else:
                kind = "missing" if head.startswith("seed") and int(head[5:]) % 2 else "changed"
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
    print(f"{lines} lines of {len(want)} hours and damaged games. Places that differ: {counts['changed']}; only where words are missing: {counts['missing']}; refused by both, with another reason: {counts['reason']}")
    return counts["changed"] == 0


def run(program, side):
    (out / f"research.{side}").unlink(missing_ok=True)
    said = subprocess.run([str(program), *options.what, options.seeds, options.rate, (out / f"research.{side}").as_posix(), options.games], stderr=subprocess.PIPE)
    (out / f"holes.{side}").write_bytes(said.stderr)
    count = said.stderr.count(b"\n")
    print(f"{side}: exit {said.returncode}, reads that the trace cannot answer: {count}")
    if said.returncode:
        sys.exit(said.stderr[-2000:].decode("utf-8", "replace"))


if options.only != "blood":
    run(options.rust, "rust")
if options.only != "rust":
    program = options.built or out / "parity_e13.exe"
    if not options.built:
        subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e13.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
    run(program, "blood")
    sys.exit(not agree())
