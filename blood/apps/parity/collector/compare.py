"""What the units K5 to K16 have told over a recorded day, table by table, beside what today's app has written of that day.

    python compare.py OUT [OTHER]           OUT and OTHER are two runs of `parity_collector play`, whose bytes that nobody ever read held another value each
        --unit K7                           only this unit's tables, with the rows that differ
        --tables                            every table that a recording holds: who tells it, how often it is read, at how many hours it was compared
        --cost                              how long each unit has read and told, an hour

A table whose rows are others in OTHER rests on something that the trace hasn't got. Its hours count as not proved, whatever they say. Ends with 1 if anything else differs."""
import argparse
from collections import defaultdict
from pathlib import Path
import re
import sys

from rows import NAMES

ROOT = Path(__file__).resolve().parents[3]
# Rows that today's collector makes for its own tables in one place, K17's.
CENTRAL = {"Clock", "Campaign", "Countries", "CountryLinks", "Provinces", "BorderConflicts", "Factions", "FactionMembers", "SliceReads"}
# Differences that are agreed: table, a word of the line, why. Those of the tables in NEVER stand on what is written there. All others are values that today's app tells an hour later: at least this many of a
# hundred rows have to stand just so in its next hour (the others change in between).
NEXT_HOUR, NEVER = 95, {"EquipmentAvailability", "ResearchTechnologies", "DesignOrganisationLiveness", "ConstructionLineOutput"}
ALLOWED = [line.split("\t") for line in (Path(__file__).with_name("allowed.tsv")).read_text(encoding="utf-8").splitlines() if line.strip() and not line.startswith("#")]


class Run:
    def __init__(self, path):
        self.told, self.rows, self.faults, self.sums, self.cost, self.hooks, self.missing, self.later = {}, defaultdict(list), [], {}, defaultdict(dict), {}, [], {}
        at = None
        for line in Path(path).read_text(encoding="utf-8", errors="replace").splitlines():
            if line.startswith("  "):
                self.rows[at].append(line)
                continue
            kind, _, rest = line.partition(" ")
            if kind == "T":
                hour, table, total, verdict = rest.split(" ", 3)
                at = (table, int(hour))
                self.told[at] = (total, verdict)
            elif kind == "L":
                hour, table, same, _, count, *_ = rest.split()
                self.later[table, int(hour)] = (int(same), int(count))
            elif kind == "E":
                self.faults.append(rest)
            elif kind == "S":
                words = rest.split()
                self.sums[words[1]] = {"unit": words[0], **{words[i]: int(words[i + 1]) for i in range(2, len(words), 2)}}
            elif kind == "C":
                hour, what = rest.split(" ", 1)
                what, _, time = what.rpartition(" ")
                self.cost[what][int(hour)] = self.cost[what].get(int(hour), 0) + int(time)
            elif kind == "H":
                name, calls = rest.split()
                self.hooks[name] = int(calls)
            elif kind == "M":
                self.missing.append(rest)


def allowed(run, table, hour):
    same, count = run.later.get((table, hour), (0, 1))
    if table not in NEVER and same * 100 < count * NEXT_HOUR:
        return None
    verdict, rows = run.told[table, hour][1], run.rows.get((table, hour), [])
    return next((why for name, word, why in ALLOWED if name == table and (word == verdict.rpartition("| ")[2] or any(word in row for row in rows) or table in ("EquipmentAvailability", "DesignOrganisationLiveness"))), None)


def derived():
    text = (ROOT / "pkg/record/tables/facts.blood").read_text(encoding="utf-8")
    words = re.search(r"fn Table.is_derived.*?\n\}", text, re.S)[0]
    numbers = set()
    for low, high in re.findall(r"id >= (\d+) && id <= (\d+)", words):
        numbers |= set(range(int(low), int(high) + 1))
    return numbers | {int(one) for one in re.findall(r"id == (\d+)", words)}


def cadences():
    text = (ROOT / "pkg/record/tables/schedule.blood").read_text(encoding="utf-8")
    body = re.search(r"pub fn Table.cadence.*?\n\}", text, re.S)[0]
    out = {}
    for names, when in re.findall(r"((?:\s*\|?\s*\.\w+)+)\s*=>\s*\.(\w+(?:\([^)]*\))?)", body):
        for name in re.findall(r"\.(\w+)", names):
            out[name] = when
    retired = re.search(r"fn Table.is_retired.*?\n\}", text, re.S)[0]
    in_map = re.search(r"fn Table.is_in_map_recording.*?\n\}", text, re.S)[0]
    return out, set(re.findall(r"\.(\w+)", retired)), set(re.findall(r"\.(\w+)", in_map))


def judged(run, other):
    """For each table: hours equal, rows in them, hours that rest on what the trace lacks, hours that differ, those that may."""
    out = defaultdict(lambda: {"equal": 0, "unproved": 0, "wrong": [], "allowed": defaultdict(int)})
    for (table, hour), (total, verdict) in run.told.items():
        one = out[table]
        if other and other.told.get((table, hour), (total,))[0] != total:
            one["unproved"] += 1
        elif verdict.startswith("equal"):
            one["equal"] += 1
        elif why := allowed(run, table, hour):
            one["allowed"][why] += 1
        else:
            one["wrong"].append(hour)
    return out


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("out")
    parser.add_argument("other", nargs="?")
    parser.add_argument("--unit")
    parser.add_argument("--tables", action="store_true")
    parser.add_argument("--cost", action="store_true")
    parser.add_argument("--lines", type=int, default=14)
    asked = parser.parse_args()
    run, other = Run(asked.out), Run(asked.other) if asked.other else None
    tables = judged(run, other)
    told_by = dict(re.findall(r'^        \.(\w+) => "(K\d+)"$', (Path(__file__).with_name("told.blood")).read_text(encoding="utf-8"), re.M))
    if asked.tables:
        when, retired, in_map = cadences()
        out = derived()
        for number, name in enumerate(NAMES):
            if number in out or name in retired:
                continue
            unit = told_by.get(name) or ("K17" if name in CENTRAL else "K3" if name == "EventFeedHistory" else "?")
            s, t = run.sums.get(name, {}), tables.get(name)
            state = "not told here" if not t else "no row on that day, " + f"{t['equal']} equal" if not s["rows"] else f"{t['equal']} equal, {t['unproved']} not proved, {len(t['wrong'])} differ, {sum(t['allowed'].values())} allowed"
            print(name, unit, when.get(name, "Hourly"), "map" if name in in_map else "full", state, s.get("rows", 0), sep="\t")
        return 0
    if asked.cost:
        for what, hours in run.cost.items():
            first, *rest = [hours[hour] for hour in sorted(hours)]
            rest.sort()
            print(f"{what:32} first {first / 1000:10,.0f} us, middle {rest[len(rest) // 2] / 1000 if rest else 0:8,.0f}, most {rest[-1] / 1000 if rest else 0:8,.0f}")
        return 0
    units = defaultdict(lambda: defaultdict(int))
    for table, one in sorted(tables.items(), key=lambda pair: (int(told_by.get(pair[0], "K0")[1:]), pair[0])):
        unit, s = told_by.get(table, "?"), run.sums[table]
        sum_of = units[unit]
        for word, count in (("tables", 1), ("hours", s["hours"]), ("rows", s["rows"]), ("tables without a row", s["rows"] == 0), ("wrong tables", bool(one["wrong"])), ("wrong rows", s["wrong_rows"] if one["wrong"] else 0), ("tables not proved", bool(one["unproved"])), ("unproved hours", one["unproved"]), ("same", s["same"]), ("changed", s["changed"]), ("whole", s["whole"])):
            sum_of[word] += count
        if asked.unit and unit != asked.unit:
            continue
        if one["wrong"] or one["unproved"] and asked.unit:
            first = one["wrong"][0] if one["wrong"] else None
            print(f"{unit} {table}: {one['equal']} hours equal, {one['unproved']} not proved, {len(one['wrong'])} differ" + (f", first {first}: {run.told[table, first][1]}" if first else ""))
            if asked.unit and first:
                for row in run.rows.get((table, first), [])[: asked.lines]:
                    print(row[:600])
    if not asked.unit:
        for unit, s in sorted(units.items(), key=lambda pair: int(pair[0][1:] or 0)):
            print(unit, *(f"{word} {count}" for word, count in s.items()), sep=", ")
    for fault in run.faults[:40]:
        if not asked.unit or told_by.get(fault.split()[1]) == asked.unit:
            print("E", fault)
    for table, one in sorted(tables.items()):
        for why, count in one["allowed"].items():
            told = [run.later[at] for at in sorted(run.later) if at[0] == table]
            later = f", {told[0][0]} of {told[0][1]} rows as in the next hour of the app" if told else ""
            print(f"allowed: {table}, {count} hours{later}: {why}")
    wrong = sum(bool(one["wrong"]) for one in tables.values())
    print(f"{len(tables)} tables, {wrong} differ, {sum(bool(one['unproved']) for one in tables.values())} rest in some hour on what the trace hasn't got")
    return 1 if wrong or run.faults else 0


if __name__ == "__main__":
    sys.exit(main())
