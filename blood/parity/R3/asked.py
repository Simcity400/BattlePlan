"""Shows that the hours, steps and histories of blood/pkg/record/hour are the Rust app's (Python 3.11+).

    python blood/parity/R3/asked.py EXPECTED INPUTS HOURS --r3 EXE [--work DIR] [--only NAME ...] [--short]

EXE is `parity_r3.main`, built. INPUTS holds NAME.battleplan for each recording of blood/parity/inputs.toml, and HOURS their
hours (blood/parity/hours). EXPECTED holds what the Rust side said, one file a question:
    NAME.lines     the histories, by lines.rs
    NAME.saves     where the recording opens, by saving.rs
    NAME.tables    every recorded table at 20 hours, by lines.rs
    NAME.cells     a digest of every table at 300 hours, by the exporter (`reference cells`)
    NAME.digests   a digest of every change of every cell, by the exporter (`reference digests`)
and made/, what following.rs wrote. None of it lies in the repository.

lines.rs, following.rs and saving.rs are examples of the `replay` crate: copy them to crates/replay/examples in a checkout of the app at
19f46a0997 and build them there. `lines RECORDING [HOURS]` prints NAME.lines, or NAME.tables. `following DIR` writes a recording
the way the recorder does while a campaign is played, with values that are made up: following.recording (the first run lasts
longer than a year, the second starts from a save inside the first, the third goes on where the first ended and is still being
written), following.commits (where each commit ends; a file cut there is what a reader finds at that moment), following.hours
(the hours to ask for: about where a table stands otherwise, an epoch or a year ends, and a log is changed later) and
rewritten.recording (the same after the recorder has laid its finished parts anew, in place). `saving FILE` prints NAME.saves, and
`saving DIR` writes the saved* files of blood/pkg/record/vectors.

Beside that our program works some of it out twice by itself, on every recording: `walk` compares steps, some rows, several hours in
one go and the hours in which nothing is said to change with plain reads; `changes` compares the logs that were changed later with the
file's own list of changes. Most of those changes lie in the forms of the campaign in format 1, where nearly all of them change a cell
again; the Rust side's answers for `following` hold some of each kind too.

The Rust app can't open the campaign in format 1 (spain1). long6 holds the same and answers for it. Format 1 has no name for six
tables and fifteen columns of others: in NAME.cells both sides must tell them as not recorded, so every line is compared. When
the six were last read (NAME.tables) only the copy can say; those lines are counted by name and left out. So are lines in which
the Rust app refuses a value that the type of a row can't hold, because rows are not typed here: our side must have values there.

Prints PASS or FAIL for each check, with how much was compared. --short leaves out the recordings of more than 100 MB.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import compare

LONG = ["long6", "long8", "uk8", "spain1"]
NAMES = ["fixture6", "fixture8", "main7", "joined7", "open8", "loads8", "lowest6", *LONG]
STANDS_IN = {"spain1": "long6"}
CHANGED_AGAIN = {"following": 300, "spain1": 1_000_000}
VALUES = re.compile(r" (complete|truncated) with \d+ rows")
TYPED = re.compile(r"unavailable: (a trait gain's class is past first observed|raid path memo ok byte invalid)$")


class Asked:
    def __init__(self, options):
        self.r3, self.expected, self.inputs, self.hours, self.work = options.r3.resolve(), options.expected, options.inputs, options.hours, options.work
        self.checks = self.failed = 0

    def say(self, what, good, why=""):
        self.checks += 1
        self.failed += not good
        print(f"{'PASS' if good else 'FAIL'}  {what}{'' if good or not why else f': {why}'}", flush=True)

    def ours(self, name, *arguments):
        done = subprocess.run([self.r3, *map(str, arguments)], capture_output=True, env={"BLOOD_THREADS": "4", **os.environ})
        path = self.work / name
        path.write_bytes(done.stdout)
        return path if done.returncode == 0 else None

    def file(self, name):
        made = self.expected.parent / "made" / f"{name}.recording"
        return made if made.exists() else self.inputs / f"{name}.battleplan"

    def hours_of(self, name, count):
        if name.startswith("following"):
            return self.expected.parent / "made" / "following.hours"
        return self.hours / f"{'campaign' if name in ('spain1', 'long6', 'long8') else name}.{count}.txt"

    def equal(self, what, answer, wanted):
        """Line by line."""
        if not answer:
            return self.say(what, False, "our side gives no answer")
        ours, theirs = answer.read_text(encoding="utf-8").splitlines(), wanted.read_text(encoding="utf-8").splitlines()
        apart = [f"{a!r} is not {b!r}" for a, b in zip(ours, theirs) if a != b]
        self.say(f"{what}: {len(theirs)} lines", theirs and not apart and len(ours) == len(theirs), f"{len(apart)} differ, {len(ours)} lines; {apart[:1]}, see {answer}")

    def lines(self, name):
        self.equal(f"{name}: the histories, and which run answers for each hour", self.ours(f"{name}.lines", "lines", self.file(name)), self.expected / f"{STANDS_IN.get(name, name)}.lines")

    def saves(self, name):
        self.equal(f"{name}: where it opens, at the last save and at the last hour", self.ours(f"{name}.saves", "saves", self.file(name)), self.expected / f"{name}.saves")

    def tables(self, name):
        answer = self.ours(f"{name}.tables", "tables", self.file(name), self.hours_of(name, 20))
        if not answer:
            return self.say(f"{name}: every table at 20 hours", False, "our side gives no answer")
        ours, theirs = answer.read_text(encoding="utf-8").splitlines(), (self.expected / f"{STANDS_IN.get(name, name)}.tables").read_text(encoding="utf-8").splitlines()
        typed = compared = unnamed = logs = 0
        apart = []
        for a, b in zip(ours, theirs):
            head = b.split()[:5]
            if TYPED.search(b) and a.split()[:5] == head and VALUES.search(a):
                typed += 1
            elif name in STANDS_IN and head[4] in compare.ADDED_TABLES and a.split()[:5] == head and 'Refused { name: "not in format"' in a and " marked " in b:
                unnamed += 1
            else:
                compared += 1
                logs += " columns digest " in b
                if a != b:
                    apart.append(f"{a!r} is not {b!r}")
        left = f", {unnamed} about when tables were read that only the copy has" if name in STANDS_IN else ""
        whole = unnamed == (len(compare.ADDED_TABLES) * len({tuple(b.split()[:4]) for b in theirs}) if name in STANDS_IN else 0)
        self.say(f"{name}: how every table stands, when it was read, and the logs: {compared} lines ({logs} of logs), {typed} left to the typed rows{left}", logs and whole and not apart and len(ours) == len(theirs),
                 f"{len(apart)} differ, {len(ours)} and {len(theirs)} lines; {apart[:2]}, see {answer}")

    def cells(self, name, *more):
        what = f"{name}: every table at its hours{', from kept sections' if more else ''}"
        like = ["--like", self.file(STANDS_IN[name])] if name in STANDS_IN else []
        answer = self.ours(f"{name}{''.join(more)}.cells", "hours", self.file(name), self.hours_of(name, 300), *more, *like)
        if name not in STANDS_IN:
            return self.equal(what, answer, self.expected / f"{name}.cells")
        copy = self.work / f"{name}.copy"
        lines = (self.expected / f"{STANDS_IN[name]}.cells").read_text(encoding="utf-8").splitlines()
        copy.write_text("".join(f"{line}\n" for line in lines if " recorded " in line), encoding="utf-8")
        self.equal(f"{what}, against the copy", answer, copy)

    def digests(self, name):
        self.equal(f"{name}: every change of every cell", self.ours(f"{name}.digests", "digests", self.file(name)), self.expected / f"{name}.digests")

    def changes(self, name):
        answer = self.ours(f"{name}.changes", "changes", self.file(name), 3)
        told = answer.read_text(encoding="utf-8").splitlines()[-1] if answer else ""
        again = int((re.search(r"(\d+) of them of a cell", told) or [0, -1])[1])
        self.say(f"{name}: {told}", told.endswith(", 0 differ") and again >= CHANGED_AGAIN.get(name, 0), f"see {answer}")

    def walk(self, name, windows, hours):
        answer = self.ours(f"{name}.walk", "walk", self.file(name), 7, windows, hours)
        told = answer.read_text(encoding="utf-8").splitlines()[-1] if answer else ""
        self.steps += int((re.search(r"(\d+) steps", told) or [0, 0])[1])
        self.say(f"{name}: {told}", told.endswith(", 0 differ"), f"see {answer}")


def main():
    parser = argparse.ArgumentParser(prog="python blood/parity/R3/asked.py")
    for name in ("expected", "inputs", "hours"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--r3", type=Path, required=True)
    parser.add_argument("--work", type=Path)
    parser.add_argument("--only", nargs="+")
    parser.add_argument("--short", action="store_true")
    options = parser.parse_args()
    options.work = options.work or Path(tempfile.mkdtemp(prefix="parity-r3-"))
    options.work.mkdir(parents=True, exist_ok=True)
    asked = Asked(options)
    asked.steps = 0
    wanted = options.only or [name for name in ["following", *NAMES] if not (options.short and name in LONG)]
    for name in wanted:
        asked.lines(name)
        if name not in ("following", "spain1"):
            asked.saves(name)
        asked.tables(name)
        asked.cells(name)
        if name in ("following", "fixture8", "long8"):
            asked.cells(name, "--kept")
        if name != "spain1":
            asked.digests(name)
        asked.changes(name)
        asked.walk(name, 60 if name in LONG else 40, 400 if name in LONG else 150)
    if "following" in wanted:
        for path in sorted((options.expected.parent / "made").glob("following-*.recording")):
            asked.digests(path.stem)
        asked.digests("rewritten")
    asked.say(f"{asked.steps} steps in all", options.only or options.short or asked.steps >= 10_000, "at least 10,000 are wanted")
    print(f"{asked.checks - asked.failed} of {asked.checks} checks pass; the answers are in {options.work}")
    return 1 if asked.failed else 0


if __name__ == "__main__":
    sys.exit(main())
