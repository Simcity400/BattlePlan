"""What our collector has told over a recorded day, table by table, beside what today's app has written of that day.

    python compare.py OUT [OTHER] --day war OUT and OTHER are two runs of `parity_collector play`, whose bytes that nobody ever read held another value each
        --unit K7                           only this unit's tables, with the rows that differ
        --tables                            every table that a recording holds: who tells it, how often it is read, at how many hours it was compared
        --crew                              OUT was played with `crew`: ends with 1 also when its threads haven't taken jobs of both the reading and the telling
        --refused                           OUT was played with `refused`, OTHER plainly. Check recovery time and every table's rows and availability against OTHER, including tables that were never refused.
        --cost                              how long each unit has read and told, an hour

--day names the recorded day by its line in allowed.tsv: the counts there are of that day alone, and an OUT of other hours is refused.

A table whose rows are others in OTHER rests on something that the trace hasn't got. Its hours count as not proved, whatever they say; so do those of a table that the app's recording doesn't hold. Ends with 1 if anything else differs."""
import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
import sys

from rows import NAMES, PACKAGES, told_by

NEXT_HOUR = 95
CLAIMS = ("next", "rows", "words", "at22", "never")
NEVER_REFUSED = frozenset({"Clock", "Campaign"})


class Entry:
    """A line of allowed.tsv: in which kind of recording, how many hours of a table, and how many of its rows in all of them, may differ on this day, in what, and what it claims of them."""

    def __init__(self, line, day):
        self.table, self.mode, counts, self.what, self.claim, self.why = line.split("\t")
        # An entry of the feed that only ours may have: `only HOUR COUNTRY DECISION`, and it alone, once.
        self.only = self.claim[5:] if self.claim.startswith("only ") else None
        # What today's app reads once a day and ours in every hour: `but HOUR`, and at that hour of the day both have to say the same.
        self.but = int(self.claim[4:]) if re.fullmatch(r"but \d+", self.claim) else None
        if self.claim not in CLAIMS and not self.only and self.but is None:
            raise SystemExit(f"allowed.tsv: {self.table} claims {self.claim!r}, which nobody checks")
        here = dict(count.split("=") for count in counts.split())
        self.hours, self.rows = (int(number) for number in here.get(day, "0/0").split("/"))
        self.used, self.told = 0, 0

    def is_borne_out(self, run, table, hour, expected_c=None, expected_l=None, min_l=None):
        """Whether the player has found what the entry claims, covering every differing row."""
        if self.but is not None:
            return hour % 24 != self.but
        if self.claim == "next":
            same, count = run.later.get((table, hour), (0, 0))
            if count <= 0 or same < 0 or same > count:
                return False
            if expected_l is not None and count != expected_l:
                return False
            if min_l is not None and count < min_l:
                return False
            return same * 100 >= count * NEXT_HOUR
        if self.claim == "rows" or self.only:
            good, count = run.claims.get((table, hour), (0, 0))
            if count <= 0:
                return False
            if expected_c is not None and count != expected_c:
                return False
            return good == count and (not self.only or run.alone == [self.only])
        return self.claim == "words"

    def covers(self, run, table, hour):
        verdict, below = run.told[table, hour][1], run.rows.get((table, hour), [])
        if verdict.startswith("other"):
            if below[:1] != ["  " + self.what]:
                return False
            ours_rows = re.search(r"ours (\d+) rows", below[0]) if below else None
            return self.is_borne_out(run, table, hour, min_l=int(ours_rows[1]) if ours_rows else None)
        found = re.match(r"differs (\d+) ours_only (\d+) rust_only (\d+) of .*\|(.*)$", verdict)
        if not found:
            return False
        changed, ours, theirs = (int(found[i]) for i in (1, 2, 3))
        may = set(self.what.split())
        if (self.claim == "words" or not set(found[4].split()) <= may or ours and "+rows" not in may or theirs and "-rows" not in may
                or not self.is_borne_out(run, table, hour, expected_c=changed, expected_l=changed + ours + theirs)):
            return False
        self.told += changed + ours + theirs
        return True

    def covers_reading(self, run, table, hour, first):
        """Ours says the last hour in which the player saw it read. `at22`: that is the first hour, when all is read, or one at 22 o'clock, and the app says that it has just been. `never`: the app has no hour."""
        found = re.fullmatch(r"ours (\w+) app (\w+)", run.read[table, hour])
        if self.what != "read" or not found:
            return False

        def was_read(verdict):
            if verdict.startswith(("nothing", "waits ", "unreadable")):
                return False
            parts = verdict.split("|")
            how = parts[1].strip() if len(parts) > 1 else ""
            return bool(how) and not how.startswith(("not read", "unavailable", "refused", "part "))

        last = next((at for at in range(hour, first - 1, -1) if (table, at) in run.told and was_read(run.told[table, at][1])), None)
        expected = "never" if last is None else str(last)
        if found[1] != expected:
            return False
        if self.claim == "at22":
            return last is not None and (last == first or last % 24 == 22) and last < hour and found[2] == str(hour)
        return self.claim == "never" and found[2] == "never"

    def takes(self):
        self.used += 1
        return self.used <= self.hours and self.told <= self.rows


def entries(mode, day):
    lines = Path(__file__).with_name("allowed.tsv").read_text(encoding="utf-8").splitlines()
    may = [Entry(line, day) for line in lines if line.strip() and not line.startswith(("#", "day\t"))]
    return [entry for entry in may if entry.mode in (mode, "both")]


def days():
    """The recorded days: name, first hour and last."""
    lines = Path(__file__).with_name("allowed.tsv").read_text(encoding="utf-8").splitlines()
    return {name: (int(first), int(last)) for _, name, first, last in (line.split("\t")[:4] for line in lines if line.startswith("day\t"))}


def expected_tables(mode):
    """Tables that a recording of this mode must report at every hour."""
    _, retired, in_map = cadences()
    out = derived()
    return {
        name for number, name in enumerate(NAMES)
        if number not in out and name not in retired and (name != "DivisionModelInputs" if mode == "full" else name in in_map)
    }


def check_day(run, day):
    known = days()
    if day not in known:
        raise SystemExit(f"allowed.tsv has no day {day!r}, only {', '.join(known)}: a new one gets a line `day` and its own counts first")
    first, last = known[day]
    hours = {hour for _, hour in run.told}
    wanted = set(range(first, last + 1))
    if hours != wanted:
        missing = sorted(wanted - hours)
        extra = sorted(hours - wanted)
        raise SystemExit(f"{day} requires hours {first} to {last}: missing {missing[:8]}, extra {extra[:8]}")


def completeness_errors(run, other, day):
    """Reject missing tables or missing hours in either run."""
    first, last = days()[day]
    want_hours = set(range(first, last + 1))
    want_tables = expected_tables(run.mode)
    seen_tables = {table for table, _ in run.told}
    errors = []
    if missing_tables := sorted(want_tables - seen_tables):
        errors.append(f"missing {len(missing_tables)} tables (first {missing_tables[:5]})")
    if extra_tables := sorted(seen_tables - want_tables):
        errors.append(f"unexpected {len(extra_tables)} tables (first {extra_tables[:5]})")
    for table in sorted(want_tables & seen_tables):
        have = {hour for t, hour in run.told if t == table}
        if have != want_hours:
            errors.append(f"{table} missing {len(want_hours - have)} hours")
            break
    if other is not None:
        if other.mode != run.mode:
            errors.append(f"other run mode {other.mode} != {run.mode}")
        missing_other = sorted(run.told.keys() - other.told.keys())
        extra_other = sorted(other.told.keys() - run.told.keys())
        if missing_other:
            errors.append(f"other run missing {len(missing_other)} table-hours (first {missing_other[0]})")
        if extra_other:
            errors.append(f"other run has {len(extra_other)} extra table-hours (first {extra_other[0]})")
    return errors


class Run:
    def __init__(self, path):
        self.told, self.rows, self.faults, self.sums, self.hooks, self.missing, self.later, self.claims, self.read, self.reading, self.mode, self.again, self.alone, self.crew = {}, defaultdict(list), [], {}, {}, [], {}, {}, {}, None, "full", {}, [], None
        self.looks = None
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
            elif kind == "A":
                hour, table, says = rest.split(" ", 2)
                self.read[table, int(hour)] = says
            elif kind == "L":
                hour, table, same, _, count, *_ = rest.split()
                self.later[table, int(hour)] = (int(same), int(count))
            elif kind == "X":
                hour, table, hours = rest.split()
                self.again[table, int(hour)] = int(hours)
            elif kind == "C":
                hour, table, good, _, count, *_ = rest.replace(",", " ").split()
                self.claims[table, int(hour)] = (int(good), int(count))
            elif kind == "G":
                self.alone.append(rest)
            elif kind == "E":
                self.faults.append(rest)
            elif kind == "S":
                words = rest.split()
                self.sums[words[0]] = {words[i]: int(words[i + 1]) for i in range(1, len(words), 2)}
            elif kind == "J":
                self.reading = json.loads(rest)
            elif kind == "K":
                self.crew = dict(zip(("threads", "rounds", "jobs", "reading", "telling"), map(int, rest.split())))
            elif kind == "Y":
                self.looks = tuple(map(int, rest.split()))
            elif kind == "D":
                self.mode = rest
            elif kind == "H":
                name, calls = rest.split()
                self.hooks[name] = int(calls)
            elif kind == "M":
                self.missing.append(rest)


def derived():
    text = (PACKAGES / "record/tables/facts.blood").read_text(encoding="utf-8")
    words = re.search(r"fn Table.is_derived.*?\n\}", text, re.S)[0]
    numbers = set()
    for low, high in re.findall(r"id >= (\d+) && id <= (\d+)", words):
        numbers |= set(range(int(low), int(high) + 1))
    return numbers | {int(one) for one in re.findall(r"id == (\d+)", words)}


def cadences():
    text = (PACKAGES / "record/tables/schedule.blood").read_text(encoding="utf-8")
    body = re.search(r"pub fn Table.cadence.*?\n\}", text, re.S)[0]
    out = {}
    for names, when in re.findall(r"((?:\s*\|?\s*\.\w+)+)\s*=>\s*\.(\w+(?:\([^)]*\))?)", body):
        for name in re.findall(r"\.(\w+)", names):
            out[name] = when
    retired = re.search(r"fn Table.is_retired.*?\n\}", text, re.S)[0]
    in_map = re.search(r"fn Table.is_in_map_recording.*?\n\}", text, re.S)[0]
    return out, set(re.findall(r"\.(\w+)", retired)), set(re.findall(r"\.(\w+)", in_map))


def judged(run, other, day):
    """For each table: hours equal, rows in them, hours that rest on what the trace lacks, hours that differ, those that may, and hours with another hour of reading."""
    out = defaultdict(lambda: {"equal": 0, "unproved": 0, "wrong": [], "allowed": defaultdict(int), "read": []})
    may = entries(run.mode, day)
    for (table, hour), (total, verdict) in sorted(run.told.items(), key=lambda pair: pair[0][1]):
        one = out[table]
        if verdict.startswith("nothing") or other and ((table, hour) not in other.told or other.told[table, hour][0] != total):
            one["unproved"] += 1
        elif verdict.startswith("equal"):
            one["equal"] += 1
        elif entry := next((entry for entry in may if entry.table == table and entry.covers(run, table, hour) and entry.takes()), None):
            one["allowed"][entry.why] += 1
        else:
            one["wrong"].append(hour)
        if (table, hour) in run.read and not verdict.startswith("nothing"):
            if entry := next((entry for entry in may if entry.table == table and entry.covers_reading(run, table, hour, days()[day][0]) and entry.takes()), None):
                one["allowed"][entry.why] += 1
            else:
                one["read"].append(hour)
    return out


def refused(run, plain, day=None):
    """A forced walk can read memory outside the trace. Name that difference too, never certify it."""
    if plain.again or plain.mode != run.mode or not plain.told:
        raise SystemExit("--refused needs a plain run of the same mode as OTHER")
    want_tables = expected_tables(run.mode)
    if day is not None:
        first, last = days()[day]
        want_hours = set(range(first, last + 1))
    else:
        all_hours = {h for _, h in run.told.keys() | plain.told.keys()}
        want_hours = set(range(min(all_hours), max(all_hours) + 1)) if all_hours else set()
    incomplete = []
    for label, side in (("run", run), ("plain", plain)):
        seen_tables = {table for table, _ in side.told}
        if missing_tables := sorted(want_tables - seen_tables):
            incomplete.append(f"{label} missing {len(missing_tables)} tables (first {missing_tables[:5]})")
        if extra_tables := sorted(seen_tables - want_tables):
            incomplete.append(f"{label} unexpected {len(extra_tables)} tables (first {extra_tables[:5]})")
        for table in sorted(want_tables & seen_tables):
            have = {hour for t, hour in side.told if t == table}
            if have != want_hours:
                incomplete.append(f"{label} {table} missing {len(want_hours - have)} hours (first {sorted(want_hours - have)[:5]})")
                break
    def how_of(verdict):
        parts = verdict.split("|")
        return parts[1].strip() if len(parts) > 1 else ""

    late = defaultdict(int)
    when = cadences()[0]
    ordinal = {name: index for index, name in enumerate(NAMES)}
    proven_recoveries = 0
    for (table, hour), hours in sorted(run.again.items(), key=lambda item: (item[0][1], item[0][0])):
        if table in NEVER_REFUSED:
            incomplete.append(f"impossible recovery for unrefusable table {table} at hour {hour}")
        elif table not in want_tables:
            incomplete.append(f"recovery for unexpected table {table} at hour {hour}")
        if hours < 1:
            incomplete.append(f"recovery {table} hour {hour} has non-positive wait {hours}")
            continue
        if hours != 1:
            late[table] = max(late[table], hours)
        since = hour - hours
        # Judge.refuse_some runs after this hour's read. Staggered tables
        # skip the recovery itself; the others take turns every five hours.
        if table in want_tables and table not in NEVER_REFUSED:
            if when.get(table, "").startswith(("Daily(", "Static")):
                if (table, since) in run.again:
                    incomplete.append(f"recovery {table} hour {hour} refused again on recovery at {since}")
            elif (ordinal[table] + since) % 5:
                incomplete.append(f"recovery {table} hour {hour} refused outside the writer's turn at {since}")
        if since not in want_hours or (table, since) not in run.told or (table, since) not in plain.told:
            incomplete.append(f"recovery {table} hour {hour} has no refusal hour {since} in trace")
        else:
            since_how = how_of(run.told[table, since][1])
            if not since_how or since_how.startswith(("not read", "unavailable", "refused", "part ")):
                incomplete.append(f"recovery {table} hour {hour} refused at ineligible hour {since} ({since_how or 'missing'})")
            for wait_hour in range(since + 1, hour):
                if (table, wait_hour) not in run.told or not run.told[table, wait_hour][1].startswith(f"waits {wait_hour - since} "):
                    incomplete.append(f"recovery {table} hour {hour} missing waits {wait_hour - since} at hour {wait_hour}")
        if (table, hour) not in run.told or "| whole " not in run.told[table, hour][1]:
            incomplete.append(f"recovery {table} hour {hour} has no whole verdict")
        elif table not in NEVER_REFUSED and (table, hour) in plain.told and "| whole " not in plain.told[table, hour][1]:
            proven_recoveries += 1
    if run.again and proven_recoveries == 0:
        incomplete.append("no recovery shows a forced whole resend against the plain run")
    changed = defaultdict(list)
    for key in sorted(run.told.keys() | plain.told.keys(), key=lambda key: (key[1], key[0])):
        table, hour = key
        if key not in run.told or key not in plain.told:
            changed[table, "missing verdict"].append(hour)
            continue
        total, verdict = run.told[key]
        before, expected = plain.told[key]
        if found := re.match(r"waits (\d+)", verdict):
            late[table] = max(late[table], int(found[1]) + 1)
        # Whole and incremental reports can encode identical rows. A partial
        # report also carries a missing count that the row checksum lacks.
        state = re.search(r"\| (unavailable|refused|part \d+ without \d+)", verdict)
        prior = re.search(r"\| (unavailable|refused|part \d+ without \d+)", expected)
        if (state and state[1]) != (prior and prior[1]):
            changed[table, state[1] if state else "availability changed"].append(hour)
        elif total != before:
            changed[table, "different rows or refusal reason"].append(hour)
    for err in incomplete:
        print(f"INCOMPLETE: {err}")
    for table, hours in sorted(late.items()):
        print(f"{table}: at least {hours} hours to recover")
    for (table, what), hours in sorted(changed.items()):
        key = table, hours[0]
        reason = next((line.strip() for line in run.rows.get(key, []) if line.startswith("  ours unavailable:")), "")
        print(f"{table}: {what} in {len(hours)} hours, first {hours[0]}", reason)
    for fault in run.faults + plain.faults:
        print("E", fault)
    print(f"refused {len(run.again)} times in {len({table for table, _ in run.again})} tables, {len(late)} not whole in the next hour, {sum(map(len, changed.values()))} table-hours differ from the plain run")
    return int(bool(incomplete or late or changed or run.faults or plain.faults or not run.again))


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("out")
    parser.add_argument("other", nargs="?")
    parser.add_argument("--day", required=True)
    parser.add_argument("--unit")
    parser.add_argument("--tables", action="store_true")
    parser.add_argument("--cost", action="store_true")
    parser.add_argument("--crew", action="store_true")
    parser.add_argument("--refused", action="store_true")
    parser.add_argument("--lines", type=int, default=14)
    asked = parser.parse_args()
    run, other = Run(asked.out), Run(asked.other) if asked.other else None
    check_day(run, asked.day)
    if asked.refused:
        if other is None:
            parser.error("--refused needs the plain run as OTHER")
        check_day(other, asked.day)
        return refused(run, other, asked.day)
    tables = judged(run, other, asked.day)
    units_of = told_by()
    if asked.tables:
        when, retired, in_map = cadences()
        out = derived()
        for number, name in enumerate(NAMES):
            if number in out or name in retired:
                continue
            s, t = run.sums.get(name, {}), tables.get(name)
            state = "not told here" if not t else "no row on that day, " + f"{t['equal']} equal" if not s["rows"] else f"{t['equal']} equal, {t['unproved']} not proved, {len(t['wrong'])} differ, {sum(t['allowed'].values())} allowed"
            print(name, units_of.get(name, "?"), when.get(name, "Hourly"), "map" if name in in_map else "full", state, s.get("rows", 0), sep="\t")
        return 0
    if asked.cost:
        if run.looks and run.looks[0] > 1:
            print(f"the reader's own looks {run.looks[1] / (run.looks[0] - 1) / 1000:,.0f} us an hour behind the gate, the longest {run.looks[2] / 1000:,.0f}")
        for kind in ("ordinary", "midnight", "whole"):
            hours = run.reading[kind]["hours"]
            for unit, cost in run.reading[kind]["units"].items():
                if hours and cost["gate_ns"] + cost["beside_ns"]:
                    print(f"{kind:9} {hours:3} hours  {unit:11} read {cost['gate_ns'] / hours / 1000:9,.0f} us  told {cost['beside_ns'] / hours / 1000:9,.0f} us")
        return 0
    units = defaultdict(lambda: defaultdict(int))
    for table, one in sorted(tables.items(), key=lambda pair: (int(units_of.get(pair[0], "K0")[1:]), pair[0])):
        unit, s = units_of.get(table, "?"), run.sums[table]
        sum_of = units[unit]
        for word, count in (("tables", 1), ("hours", s["hours"]), ("rows", s["rows"]), ("tables without a row", s["rows"] == 0), ("wrong tables", bool(one["wrong"])), ("wrong rows", s["wrong_rows"] if one["wrong"] else 0), ("read at another hour", bool(one["read"])),
                            ("tables not proved", bool(one["unproved"])), ("unproved hours", one["unproved"]), ("same", s["same"]), ("changed", s["changed"]), ("whole", s["whole"])):
            sum_of[word] += count
        if asked.unit and unit != asked.unit:
            continue
        if one["wrong"] or one["unproved"] and asked.unit:
            first = one["wrong"][0] if one["wrong"] else None
            print(f"{unit} {table}: {one['equal']} hours equal, {one['unproved']} not proved, {len(one['wrong'])} differ" + (f", first {first}: {run.told[table, first][1]}" if first else ""))
            if asked.unit and first:
                for row in run.rows.get((table, first), [])[: asked.lines]:
                    print(row[:600])
        if one["read"]:
            print(f"{unit} {table}: read at another hour in {len(one['read'])} hours, first {one['read'][0]}: {run.read[table, one['read'][0]]}")
    if not asked.unit:
        for unit, s in sorted(units.items(), key=lambda pair: int(pair[0][1:] or 0)):
            print(unit, *(f"{word} {count}" for word, count in s.items()), sep=", ")
    for fault in run.faults[:40]:
        if not asked.unit or units_of.get(fault.split()[1]) == asked.unit:
            print("E", fault)
    for table, one in sorted(tables.items()):
        for why, count in one["allowed"].items():
            print(f"allowed: {table}, {count} hours: {why}")
    missing_allowed = []
    for entry in entries(run.mode, asked.day):
        if entry.hours and entry.table not in tables:
            missing_allowed.append(entry.table)
            print(f"allowed.tsv has {entry.table}, which this doesn't")
    incomplete = completeness_errors(run, other, asked.day)
    for err in incomplete:
        print(f"INCOMPLETE: {err}")
    wrong = sum(bool(one["wrong"]) for one in tables.values())
    late = sum(bool(one["read"]) for one in tables.values())
    unproved_note = "" if other is not None else " (no second run)"
    print(f"{len(tables)} tables, {wrong} differ, {late} read at another hour, {sum(bool(one['unproved']) for one in tables.values())} rest in some hour on what the trace hasn't got{unproved_note}")
    idle = asked.crew and not (run.crew and run.crew["reading"] and run.crew["telling"])
    if asked.crew:
        print("the crew:", ", ".join(f"{name} {count}" for name, count in run.crew.items()) if run.crew else "nobody started it", "- NOTHING IS SHOWN of it" if idle else "")
    return 1 if wrong or late or run.faults or idle or incomplete or missing_allowed else 0


if __name__ == "__main__":
    sys.exit(main())
