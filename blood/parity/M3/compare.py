"""Compares the map's hour with the Rust app: python compare.py WHAT PROGRAM RECORDING ..

    cells PROGRAM RECORDING HOURS RUST [PART OF]   every table at each `RUN HOUR` of HOURS, from the history in memory and straight
                                                   from the file. RUST: cells.txt of `reference cells RECORDING --hours HOURS`, or its .gz
    standings PROGRAM RECORDING HOURS RUST         how each table stands, and when each owner's rows were read. RUST: what
                                                   blood/parity/R3/lines.rs prints for RECORDING and HOURS
    walk PROGRAM RECORDING SEED STEPS              along every history of the recording: each cell against a fresh read, and the
                                                   differences between two hours against all rows. Each hour is shown, then the one
                                                   before it, then it again
    layers PROGRAM RECORDING SEEDS STEPS [OTHER]   made-up layers in every way a map shows them, for each seed of `FIRST-LAST`: what they
                                                   kept against a build from nothing. OTHER is a second recording that comes into the same
                                                   view, or a list NAME.commits of the lengths that RECORDING had while it was written

HOURS of `cells` come from hours.py. PROGRAM is blood/apps/parity/M3, built. Ends with 1 when something differs."""
import collections
import gzip
import pathlib
import re
import subprocess
import sys


def lines_of(path):
    path = pathlib.Path(path)
    opened = gzip.open(path, "rt", encoding="utf-8") if path.suffix == ".gz" else open(path, encoding="utf-8")
    with opened as file:
        yield from (line.rstrip("\n") for line in file)


def asked(program, *words):
    start = [program] if sys.platform == "win32" or not program.endswith(".exe") else ["wine", program]
    got = subprocess.run([*start, *words], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if got.returncode not in (0, 1):
        raise SystemExit(f"{' '.join(words)} ended with {got.returncode}: {got.stdout[-600:].decode('utf-8', 'replace')}")
    return got.returncode, got.stdout.decode("utf-8").splitlines()


def split(line):
    head, _, rest = line.partition(" standing ")
    return head.partition(" refused")[0], rest


def cells(program, recording, hours, rust, *part):
    theirs = {split(line)[0]: line for line in lines_of(rust)}
    table = lambda head: " ".join(head.split(" ")[4:])
    failed = False
    for way in ("history", "columns"):
        _, told = asked(program, way, recording, hours, *part)
        ours = {split(line)[0]: line for line in told if line.startswith("run ")}
        mine = {table(head) for head in ours}
        same, withheld, bad = 0, 0, []
        for head, line in theirs.items():
            if table(head) not in mine:
                continue
            got = ours.get(head, "nothing")
            if got == line:
                same += 1
            elif " withheld: " in got and split(got)[1].split(" ")[0] == split(line)[1].split(" ")[0]:
                # Without values at the hour the exporter still counts what lies in the file. How the table stands is the same.
                withheld += 1
            else:
                bad.append((line, got))
        extra = [head for head in ours if head not in theirs]
        left = {table(head) for head in theirs} - mine
        print(f"{way}: {same} lines equal, {len(bad)} differ, {withheld} withheld with the same standing, {len(extra)} that only ours has, {len(mine)} tables"
              + ("" if part else f", {len(left)} left out"))
        notes = [line for line in told if not line.startswith("run ")]
        for note in notes[:8]:
            print("  ", note)
        for line, got in bad[:6]:
            print("   rust:", line)
            print("   ours:", got)
        # A history that leaves its work to the file proves nothing about itself.
        failed |= bool(bad or extra or not same or (left and not part) or any("left to the file" in note or "not held" in note for note in notes))
    return failed


def standings(program, recording, hours, rust):
    log = re.compile(r" (log|rows 3 to 199): |is answered by another run")
    want, typed = set(), set()
    for line in lines_of(rust):
        if log.search(line):
            continue
        line = re.sub(r" (hourly|daily|sliced|static) marked (true|false) read ", " read ", line)
        # The Rust app's typed rows refuse a cell that a row can't say. The map reads columns; the rows are R1's and R2's.
        if line.endswith("is not recorded and its row cannot say so"):
            typed.add(" ".join(line.split(" ")[:5]))
        want.add(re.sub(r"by owner at -?\d+ digest", "by owner digest", line))
    code, got = asked(program, "standings", recording, hours)
    lacking = "is not in this session of the recording"
    head = lambda line: " ".join(line.split(" ")[:5])
    told, got = [line for line in got if not line.startswith("run ")], [line for line in got if line.startswith("run ")]
    kind = lambda line: (head(line), " read " in line or " withheld: " in line)
    answered = {kind(line) for line in got}
    silent = [line for line in want if line.startswith("run ") and kind(line) not in answered]
    same = sum(line in want for line in got)
    rows = [line for line in got if line not in want and head(line) in typed and " complete with " in line]
    session = sum(lacking in line for line in got)
    bad = [line for line in got if line not in want and lacking not in line and line not in rows]
    print(f"standings: {same} lines equal, {len(bad)} differ, {len(rows)} left to the typed rows, {session} of tables that the session lacks, {len(silent)} not answered")
    for line in [*told[:9], *silent[:4]]:
        print("  ", line)
    for line in bad[:6]:
        print("   ours:", line)
        print("   rust:", [one for one in want if one.startswith(head(line) + " ")][:2])
    return bool(code or bad or silent or not same)


def walk(program, recording, seed, steps):
    code, got = asked(program, "walk", recording, seed, steps)
    print("walk:", *got[:1])
    for line in got[1:7]:
        print("  ", line)
    return code != 0


def layers(program, recording, seeds, steps, *other):
    first, _, last = seeds.partition("-")
    failed, met = False, collections.Counter()
    for seed in range(int(first), int(last or first) + 1):
        code, got = asked(program, "layers", recording, str(seed), steps, *other)
        for count, name in re.findall(r"(\d+) ([a-z ]+)", got[0] if got else ""):
            met[name] += int(count)
        if code or not got or not got[0].endswith("; 0 wrong"):
            failed = True
            print(f"layers: seed {seed}")
            for line in got[:7]:
                print("  ", line)
    print("layers:", ", ".join(f"{count} {name}" for name, count in met.items()))
    # Without results that were kept nothing was held to anything.
    return failed or not met["kept"] or not met["turns"]


if len(sys.argv) < 5 or sys.argv[1] not in ("cells", "standings", "walk", "layers"):
    raise SystemExit(__doc__)
sys.exit({"cells": cells, "standings": standings, "walk": walk, "layers": layers}[sys.argv[1]](*sys.argv[2:]))
