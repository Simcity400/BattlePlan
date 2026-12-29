"""Shows what the checks of `dev oracle` can see: python -B planted.py WORK RUN [RUN ..] [--whole] [--update] [--threads N]

RUN is a finished play of dated.py (run1936_XX), WORK the folder with parity_saves_joined.exe. Every fault is planted in memory: one number of a row
changed by one, a row with the cells of the next one, a row with those of another country. The play is only read.

Without --whole it plants in the tables that saves-joined/held.tsv calls held: one column of each that is known to be checked, the next row and another
country's row. A fault that was seen before and no longer is ends with 1, and so does a recounted table with an unseen fault. --whole plants in every
number column of every table that has rows, and --update writes held.tsv anew from that. Several plays count together: a war shows what peace does not.
"""
import argparse
import collections
import csv
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
PACKAGE = HERE.parents[1] / "pkg"
HELD = HERE / "held.tsv"
# Folders of pkg/oracle whose check has another name in planted.blood, or two.
BESIDE = {"production": ["production", "production_output"], "construction": ["construction", "construction_output"], "fuel_demand": ["economy"],
          "country_rosters": ["pass_inputs"], "naval_missions": ["pass_inputs"]}
FAULTS = ("by one", "next row", "other country")


def checks():
    """The checks that name each table, read from their source. One that is missing here shows as an unseen fault, never as a seen one."""
    row_table = dict(re.findall(r"impl Tabled for record\.tables\.[\w.]*?(\w+Row) \{ fn table\(\) -> record\.tables\.Table \{ \.(\w+) \}",
                                (PACKAGE / "record/derive/frame/tabled.blood").read_text(encoding="utf-8")))
    # A row shared by two tables can only name one in Tabled. complete_in names the other explicitly.
    rows = (PACKAGE / "record/tables/rows.blood").read_text(encoding="utf-8")
    tables = set(re.findall(r"\.(\w+) => record\.rows\.Row\.columns<", rows)) | set(row_table.values())
    named = collections.defaultdict(list)
    for folder in sorted([*(PACKAGE / "oracle/rest").iterdir(), *(PACKAGE / "oracle/state").iterdir()]):
        if not folder.is_dir():
            continue
        # A file can define more checks after an inline test. Skip only the test,
        # up to the next unindented declaration.
        text = "\n".join(re.sub(r'^test ".*?(?=^\w|\Z)', "", file.read_text(encoding="utf-8"), flags=re.M | re.S)
                         for file in sorted(folder.glob("*.blood")) if not file.name.endswith("_tests.blood"))
        found = {row_table[name] for name in re.findall(r"\b\w+Row\b", text) if name in row_table} | {name for name in re.findall(r"\.(\w+)\b", text) if name in tables}
        for table in found:
            named[table] += [name for name in BESIDE.get(folder.name, [folder.name]) if name not in named[table]]
    recount = (PACKAGE / "oracle/recount/recount.blood").read_text(encoding="utf-8")
    counted = re.findall(r"\.(\w+)", "".join(re.findall(r"pub const COUNTED\w*:.*?= \[(.*?)\]", recount, re.S)))
    for table in counted:
        if table in tables:
            named[table].insert(0, f"recount:{table}")
    # A wrong row in a table that is counted from shows in the sum. That proves the two agree, and no more.
    for groups, sources in re.findall(r"^        (\.\w+(?: \| \.\w+)*) => \[([^\]]+)\]$", re.search(r"fn sources_of.*?\n}", recount, re.S)[0], re.M):
        for source in re.findall(r"\.(\w+)", sources):
            named[source] += [f"recount:{table}" for table in re.findall(r"\.(\w+)", groups)]
    return tables, named, [table for table in counted if table in tables]


def told_by(folder, name):
    text = (folder / f"{name}.out").read_text(encoding="utf-8")
    if not text.rstrip().endswith("\ndone"):
        sys.exit(f"{name} has no end: {text[-600:]}")
    return [line.split("\t") for line in text.splitlines() if "\t" in line]


def run_plan(work, run, plan, name):
    """One program with its share of the plan. The arguments are those that dated.py used."""
    run = run / "run01"
    proof = json.loads((run / "dated-result.json").read_text(encoding="utf-8"))
    replay, = (run / "sessions").glob("*/*.battleplan")
    folder = work / "planted"
    folder.mkdir(exist_ok=True)
    lines = folder / f"{name}.plan"
    lines.write_text("\n".join(plan) + "\n", encoding="utf-8", newline="\n")
    env = dict(os.environ, BATTLEPLAN_CACHE=str(folder / f"cache-{name}"))
    game = Path(proof["source_save"]).parents[2] / "game"
    done = subprocess.run([work / "parity_saves_joined.exe", "--plant", lines, replay, run / "dated.hoi4", "--hour", str(proof["save_hour"]), "--branch", "1",
                           "--game-dir", game, "--user-dir", proof["profile"]], env=env, capture_output=True, encoding="utf-8", errors="replace", timeout=1500)
    (folder / f"{name}.out").write_text(done.stdout + done.stderr, encoding="utf-8")
    return told_by(folder, name)


def held_before():
    held = {}
    if HELD.exists():
        lines = HELD.read_text(encoding="utf-8").splitlines()[1:]
        for table, how, seen, summed, unseen, rows in csv.reader(lines, delimiter="\t"):
            held[table] = (how, seen.split() + summed.split(), unseen.split(), rows.split(", ") if rows else [])
    return held


def plan_of(named, counted, held, whole):
    plan = []
    for table, by in sorted(named.items()):
        if whole:
            plan.append(f"{table} * {' '.join(by)}")
        elif table in counted:
            plan.append(f"{table} * {' '.join(by)}")
        elif table in held and held[table][1]:
            plan.append(f"{table} {held[table][1][0]} {held[table][0]}")
    return plan


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("runs", nargs="+", type=Path)
    parser.add_argument("--whole", action="store_true")
    parser.add_argument("--update", action="store_true")
    parser.add_argument("--told", action="store_true", help="the programs ran elsewhere and WORK/planted holds what they said")
    parser.add_argument("--threads", type=int, default=2, help="programs at once, each about 1.2 GB")
    asked = parser.parse_args()
    if asked.update and not asked.whole:
        parser.error("--update needs --whole")
    tables, named, counted = checks()
    held = held_before()
    plan = plan_of(named, counted, held, asked.whole)
    shares = [(run, plan[lane::asked.threads], f"{run.name}-{lane}") for run in asked.runs for lane in range(asked.threads)]
    with ThreadPoolExecutor(asked.threads) as pool:
        told = list(pool.map(lambda one: told_by(asked.work / "planted", one[2]) if asked.told else run_plan(asked.work, *one), shares))
    seen, tried, slow = collections.defaultdict(dict), set(), {}
    bad = 0
    for lines in told:
        for line in lines:
            if line[0] == "clean":
                if not line[2].startswith("0 ") or not line[3].startswith("0 "):
                    print("not clean before any fault:", *line)
                    bad += 1
                slow[line[1]] = int(line[4].split()[0])
            elif len(line) == 4 and line[1] in FAULTS:
                tried.add(line[0])
                place = (line[1], line[2])
                if seen[line[0]].get(place, "UNSEEN") == "UNSEEN":
                    seen[line[0]][place] = line[3]
    # The plan itself can lose a check. Require the tables witnessed by earlier plays
    # even if no current check names them. Only --whole visits row-only witnesses.
    expected = set(counted)
    for table, (_, columns, _, rows) in held.items():
        if columns or (asked.whole and rows):
            expected.add(table)
    for table in sorted(expected - tried):
        print(f"NO FAULT TRIED {table}")
        bad += 1
    # A surviving row swap must not hide the disappearance of a previously checked cell.
    for table in sorted(expected & tried & held.keys()):
        _, columns, _, rows = held[table]
        required = columns if asked.whole or table in counted else columns[:1]
        demanded = [("by one", column) for column in required] + [(fault, "*") for fault in rows]
        for fault, column in demanded:
            if (fault, column) not in seen[table]:
                print(f"NO FAULT TRIED {table} {fault} {column}")
                bad += 1
    for table in sorted(tried):
        for (fault, column), by in seen[table].items():
            if by != "UNSEEN":
                continue
            was_seen = table in held and (column in held[table][1] if fault == "by one" else fault in held[table][3])
            if (table in counted or was_seen) and not (table in held and fault == "by one" and column in held[table][2]):
                bad += 1
                print(f"UNSEEN {table} {fault} {column}")
    if asked.update and not bad:
        # A table that is itself counted again counts as proved by that; one that only a sum is counted from proves no more than the sum.
        rows = ["table\tchecks\tcolumns held\tcolumns that only show in a sum\tcolumns unseen\twhole rows seen"]
        for table in sorted(tried):
            got = {place: by for place, by in seen[table].items() if by != "UNSEEN"}
            by = " ".join(sorted(set(got.values()))) or "nothing"
            columns = [name for fault, name in seen[table] if fault == "by one"]
            of = {name: got.get(("by one", name), "UNSEEN") for name in columns}
            summed = [name for name in columns if of[name].startswith("recount:") and of[name] != f"recount:{table}"]
            rows.append("\t".join([table, by, " ".join(name for name in columns if of[name] != "UNSEEN" and name not in summed), " ".join(summed), " ".join(name for name in columns if of[name] == "UNSEEN"),
                                   ", ".join(fault for fault in FAULTS[1:] if (fault, "*") in got) or '""']))
        HELD.write_text("\n".join(rows) + "\n", encoding="utf-8", newline="\n")
        print(f"{HELD.name}: {len(rows) - 1} tables")
    count = collections.Counter(by != "UNSEEN" for own in seen.values() for by in own.values())
    print(f"{len(tried)} tables, {count[True]} faults seen, {count[False]} unseen, {bad} of them that have to be seen")
    print("slowest:", ", ".join(f"{name} {time} ms" for name, time in sorted(slow.items(), key=lambda one: -one[1])[:8]))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
