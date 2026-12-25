"""charts.py OURS RUST [--show N] [--only NAME]: what every dataset answers, held against the replies of the Rust app.

OURS is what `parity_charts replies` wrote, RUST what `reference answers --full on` wrote: DATASET[NAME=CHOICE,..]@BRANCH/HOUR.json.
Rows are found by their keys and columns by theirs, those of charts by the country's slot; reasons are compared as words. A name, a colour
or a picture that ours cannot know without the game's files is counted and not compared. A line for each dataset: in how many answers
nothing differs, and else which columns do, with the first rows that show it. Exit 1 when anything differs."""
import argparse
import collections
import json
import pathlib
import re
import sys

SEEN = 9
UNREAD = re.compile(r"game content|^Country identities are read only|no game$|^Line battalions and support companies cannot be told apart|^The recording's names do not hold how")
NAMELESS = (("notApplicable", "This dataset holds no name column, so its rows are named by their key only."),)


def cell(value, reasons):
    """A cell of the app as something that compares: numbers rounded, reasons as words."""
    if isinstance(value, bool) or value is None or isinstance(value, str):
        return value
    if isinstance(value, (int, float)):
        return round(float(value), SEEN)
    if isinstance(value, list):
        return tuple(cell(one, reasons) for one in value)
    said = {key: held for key, held in value.items() if key != "reason"}
    if "reason" not in value:
        return tuple((kind, reasons[at] if isinstance(at, int) else at) for kind, at in said.items())
    return (*((kind, cell(held, reasons)) for kind, held in said.items()), reasons[value["reason"]])


def own_cell(value):
    """The same for one of ours, which has its reason in words."""
    if isinstance(value, dict):
        reason = value.get("reason")
        said = [(kind, own_cell(held)) for kind, held in value.items() if kind != "reason"]
        return (*said, reason) if reason is not None else tuple(said)
    return tuple(own_cell(one) for one in value) if isinstance(value, list) else cell(value, [])


def is_unread(value):
    """Whether ours waits for the game's files here, which the program of this comparison does not have."""
    return isinstance(value, tuple) and any(isinstance(one, tuple) and is_unread(one) or isinstance(one, str) and UNREAD.search(one) for one in value) or isinstance(value, str) and bool(UNREAD.search(value))


def app_table(reply):
    """The words said instead of rows, the notes, and the rows by key: a cell for each column."""
    reasons, reading = reply["reasons"], reply["readings"][0]
    names = ["name", *(column["key"] for column in reply["columns"])]
    if "notRecorded" in reading:
        return reasons[reading["notRecorded"]], {}, {}
    notes = {name: held if name == "unplaced" else reasons[next(at for key, at in reversed(held.items()) if at is not None)] for name, held in reading.get("notes", {}).items()}
    return None, notes, {row[0]: {name: cell(held, reasons) for name, held in zip(names, row[1:])} for row in reading["rows"]}


def app_log(reply):
    """The gaps, and each occurrence by its position: its hours, its cells and those of the rows below it."""
    reasons = reply["reasons"]
    gaps = [(gap["first"]["hour"], gap["last"]["hour"], gap["kind"], reasons[gap["reason"]]) for gap in reply["gaps"]]
    keys = [column["key"] for column in reply["columns"]]

    def line(cells):
        return {name: cell(held, reasons) for name, held in zip(keys, cells)}
    return gaps, {row["position"]: (row["id"], row["born"], row["amended"], [line(row["cells"]), *(line(child["cells"]) for child in row["children"])]) for row in reply["occurrences"]}


def own_log(reply):
    gaps = [(gap["first"], gap["last"], gap["kind"], gap["reason"]) for gap in reply["gaps"]]
    return gaps, {row["position"]: (row["id"], row["born"], row["amended"], [{name: own_cell(held) for name, held in line.items()} for line in row["cells"]]) for row in reply["occurrences"]}


class Found:
    """What differs in one answer, by what it is; and how many cells wait for the game's files, by column."""

    def __init__(self):
        self.wrong, self.unread = collections.defaultdict(list), collections.Counter()

    def note(self, what, where, own, other):
        self.wrong[what].append((where, own, other))

    def cells(self, where, ours, theirs):
        for name, other in theirs.items():
            own = ours.get(name, "no such column")
            if own == other or name == "name" and other == NAMELESS:
                continue
            if is_unread(own) or own is None and (isinstance(other, str) and ("/" in other or other.startswith(("#", "series ")))):
                self.unread[name] += 1
            else:
                self.note(f"column {name}", where, own, other)


def differences(hour, ours, theirs):
    out = Found()
    if not theirs.startswith("{") or not ours.startswith("{"):
        if theirs.startswith("{") or ours.startswith("{"):
            out.note("refused by one side", "", ours[:200], theirs[:200])
        elif theirs.split(": ", 1)[-1] != ours:
            out.note("refused in other words", "", ours[:200], theirs[:200])
        return out
    ours, theirs = json.loads(ours), json.loads(theirs)
    if "occurrences" in theirs:
        (gaps, rows), (gaps2, rows2) = own_log(ours), app_log(theirs)
        # The app's reply holds what began in the asked hour alone.
        gaps = [gap for gap in gaps if gap[0] <= hour <= gap[1]]
        rows = {at: row for at, row in rows.items() if row[1] == hour}
        if gaps != gaps2:
            out.note("gaps", "", [gap for gap in gaps if gap not in gaps2][:3], [gap for gap in gaps2 if gap not in gaps][:3])
        if len(rows) != len(rows2):
            out.note("how many rows", "", len(rows), len(rows2))
        for at in sorted(rows.keys() & rows2.keys()):
            own, other = rows[at], rows2[at]
            for name, place in (("id", 0), ("born", 1), ("amended", 2)):
                if own[place] != other[place]:
                    out.note(name, at, own[place], other[place])
            if len(own[3]) != len(other[3]):
                out.note("rows below", at, len(own[3]), len(other[3]))
            for place, (left, right) in enumerate(zip(own[3], other[3])):
                out.cells(f"{at}/{place}", left, right)
        return out
    if "runs" in theirs:
        # The app's reply holds what stood in the asked hour alone.
        runs = sorted((tuple(run) for run in ours["runs"] if run[4] is None or run[4] >= hour), key=str)
        runs2 = sorted((tuple(run) for run in theirs["runs"]), key=str)
        if runs != runs2:
            out.note("spans", "", [run for run in runs if run not in runs2][:3], [run for run in runs2 if run not in runs][:3])
        gaps = [(gap["first"], gap["last"], gap["kind"], gap["reason"]) for gap in ours["gaps"] if gap["last"] is None or gap["last"] >= hour]
        gaps2 = [(gap["first"]["hour"], gap["last"] and gap["last"]["hour"], gap["kind"], theirs["reasons"][gap["reason"]]) for gap in theirs["gaps"]]
        if gaps != gaps2:
            out.note("gaps", "", gaps[:3], gaps2[:3])
        return out
    why, notes, rows = app_table(theirs)
    own = {key: {name: own_cell(held) for name, held in cells.items()} for key, cells in ours["rows"]}
    if why is not None:
        if own or ours["missing"] != why:
            out.note("said instead of rows", "", f"{len(own)} rows, {ours['missing']}", why)
        return out
    if ours["missing"] and is_unread(ours["missing"]) and not own:
        out.unread["the whole answer"] += 1
        return out
    for name in ("missing", "refused", "breakdown", "unplaced"):
        if (ours[name] or None) != notes.get(name) and not (isinstance(ours[name], str) and is_unread(ours[name])):
            out.note(f"note {name}", "", ours[name], notes.get(name))
    if rows and all({"slot", "part", "key"} <= row.keys() for row in rows.values()):
        figures = [column["key"] for column in theirs["columns"] if column["kind"] == "value" and column["key"] not in ("slot", "part", "key")]
        by_part = {}
        for key, cells in own.items():
            slot, _, part = key.rpartition("#")[2].partition(":")
            if slot.isdigit():
                by_part[int(slot), int(part or 0)] = cells
        for key, row in rows.items():
            mine = by_part.get((int(row["slot"] or 0), int(row["part"] or 0)))
            names = [name for name in figures if row[name] is not None or mine and mine.get(name) is not None]
            if mine is None:
                out.note("rows of the app alone", key, None, {name: row[name] for name in names})
                continue
            for name in names:
                held = mine.get(name, "no such column")
                if held != row[name] and not is_unread(held):
                    out.note(f"figure {name}", key, held, row[name])
        return out
    for key in rows.keys() - own.keys():
        out.note("rows of the app alone", key, None, rows[key])
    for key in own.keys() - rows.keys():
        out.note("rows of ours alone", key, own[key], None)
    order, order2 = [key for key in own if key in rows], [key for key in rows if key in own]
    if order != order2:
        at = next(at for at, (left, right) in enumerate(zip(order, order2)) if left != right)
        out.note("order", at, order[at:at + 4], order2[at:at + 4])
    if ours["breakdown"] and is_unread(ours["breakdown"]):
        rows = {key: {name: held for name, held in row.items() if not name.startswith("part:")} for key, row in rows.items()}
    for key in order2:
        out.cells(key, own[key], rows[key])
    return out


def main():
    asked = argparse.ArgumentParser(usage=__doc__)
    asked.add_argument("ours", type=pathlib.Path)
    asked.add_argument("rust", type=pathlib.Path)
    asked.add_argument("--show", type=int, default=2)
    asked.add_argument("--only", default="")
    asked = asked.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    equal, wrong, absent, waiting = 0, 0, [], collections.Counter()
    for folder in sorted(path for path in asked.rust.iterdir() if path.is_dir() and path.name.startswith(asked.only)):
        found, unread, answers, same = collections.defaultdict(list), collections.Counter(), 0, 0
        for path in sorted(folder.iterdir()):
            mine = asked.ours / folder.name / path.name
            if not mine.is_file():
                continue
            answers += 1
            one = differences(int(path.stem), mine.read_text(encoding="utf-8"), path.read_text(encoding="utf-8"))
            same += not one.wrong
            unread.update(one.unread)
            for what, places in one.wrong.items():
                found[what] += [(path.stem, *place) for place in places]
        waiting.update(unread)
        if not answers:
            absent.append(folder.name)
        elif not found:
            equal += 1
        else:
            wrong += 1
            print(f"{folder.name}: {same} of {answers} answers equal")
            for what, places in found.items():
                print(f"    {what}: {len(places)}")
                for hour, where, own, other in places[:asked.show]:
                    print(f"        {hour} {where}\n            ours {str(own)[:300]}\n            app  {str(other)[:300]}")
    print(f"not compared, because the program has no game: {sum(waiting.values())} cells, {dict(waiting.most_common(12))}")
    print(f"{equal} equal, {wrong} differ, {len(absent)} not answered by ours: {' '.join(absent)}")
    return 1 if wrong or absent else 0


sys.exit(main())
