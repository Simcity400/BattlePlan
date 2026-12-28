"""Compares the answers of both sides table by table and says for each part how many lines both wrote and how many differ
(Python 3.11+).

usage: python apps/parity/W2/compare.py OUT [PART ..] [-- PROGRAM]

OUT is the folder that w2-reference filled. PROGRAM is the built Blood side; it is run first, and what it wrote before is
deleted, so that nothing old counts as equal. Without `-- PROGRAM` the answers that lie there are compared. SHOW=n shows the
first difference of n tables.
"""
from collections import Counter
from pathlib import Path
import os
import subprocess
import sys

SHOW = int(os.environ.get("SHOW", "6"))
WIDE = int(os.environ.get("WIDE", "260"))


def tables(path):
    out = []
    for line in path.read_bytes().split(b"\n"):
        if line.startswith(b"table "):
            out.append([])
        if out:
            out[-1].append(line)
    return out


def said(line):
    return line.decode("utf-8", "replace")[:WIDE]


def show(want, got, at):
    step = next((i for i in range(min(at, len(want) - 1), -1, -1) if not want[i].startswith(b" ")), 0)
    steps = [said(line) for line in want[:step + 1] if not line.startswith(b" ")]
    print(f"== {said(want[0])}, line {at}, after: {' / '.join(steps[-4:])}")
    for line in want[max(0, at - 2):at]:
        print("     both ", said(line))
    for line in want[at:at + 3]:
        print("     rust ", said(line))
    for line in got[at:at + 3]:
        print("     blood", said(line))


def compare(folder, part):
    want, got = tables(folder / f"{part}.rust"), tables(folder / f"{part}.blood")
    lines = sum(len(own) for own in want)
    wrong, bad, kinds = 0, 0, Counter()
    for number in range(max(len(want), len(got))):
        a = want[number] if number < len(want) else []
        b = got[number] if number < len(got) else []
        if a == b and not any(line.strip() for line in a[1:]):
            print(f"{part}: no answer for {said(a[0])}")
            wrong += 1
            bad += 1
            continue
        if a == b:
            continue
        bad += 1
        places = [at for at in range(max(len(a), len(b))) if a[at:at + 1] != b[at:at + 1]]
        wrong += len(places)
        first = a[places[0]] if places[0] < len(a) else b"too many"
        kinds[said(first).split()[0] if first.strip() else "end"] += 1
        if bad <= SHOW and a:
            show(a, b, places[0])
    if not want:
        wrong += 1
        print(f"{part}: nothing from the Rust side")
    print(f"{part}: {lines} lines, {wrong} differ, {bad} of {len(want)} tables {dict(kinds.most_common())}")
    return wrong


def main(arguments):
    at = arguments.index("--") if "--" in arguments else len(arguments)
    given, program = arguments[:at], arguments[at + 1:]
    if not given:
        sys.exit(__doc__)
    folder = Path(given[0]).resolve()
    parts = given[1:] or sorted(path.stem for path in folder.glob("*.rust"))
    if program:
        for part in parts:
            (folder / f"{part}.blood").unlink(missing_ok=True)
        if code := subprocess.run([*program, str(folder), *parts]).returncode:
            print(f"the Blood side ended with {code}")
    wrong = 0
    for part in parts:
        if not (folder / f"{part}.blood").is_file():
            print(f"{part}: nothing from the Blood side, 1 differ")
            wrong += 1
            continue
        wrong += compare(folder, part)
    print(f"{len(parts)} parts, {wrong} lines differ")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main(sys.argv[1:]))
