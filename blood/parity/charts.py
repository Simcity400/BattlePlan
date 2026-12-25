"""charts.py OURS RUST [--show N] [--only NAME]: what every dataset answers, held against the replies of the Rust app.

OURS is what `parity_charts replies` wrote, RUST what `reference answers --full on` wrote: DATASET[NAME=CHOICE,..]@BRANCH/HOUR.json.
Rows are found by their keys and columns by theirs, those of charts by the country's slot; reasons are compared as words. With
`--no-game` a name, a colour or a picture that ours cannot know without the game's files is counted and not compared; else it is a difference. A line for each dataset: in how many answers
nothing differs, and else which columns do, with the first rows that show it; the equal ones that hold nothing are named. An hour that the app
answered and ours did not write is not answered, whatever the other hours say. Exit 1 when anything differs or is not answered."""
import argparse
import collections
import json
import pathlib
import re
import sys

SEEN = 9
UNREAD = re.compile(r"game content|^Country identities are read only|no game$|^Line battalions and support companies cannot be told apart|^The recording's names do not hold how")
DECIDED = {("production.produced-models", "payload")}   # made from the figure columns when somebody asks (notes/units/F5.md)
KEPT_FREE = ("politics.focus", "politics.active-ideas", "production.civilian-use")   # tables whose rows of slots that nobody holds are a fault of the app (charts.toml)
NOT_A_NUMBER = {("land.battle-details", "id")}   # the app counts from wherever it began to read, two rows of one reply may have the same (charts.toml)
MONTH_DOUBTED = "Losses this month before the last load are not counted"   # fault 25 of the app (charts.toml)
NAMELESS = (("notApplicable", "This dataset holds no name column, so its rows are named by their key only."),)


def cell(value, reasons):
    """A cell of the app as something that compares: numbers rounded, reasons as words."""
    if isinstance(value, bool) or value is None or isinstance(value, str):
        return value
    if isinstance(value, (int, float)):
        return round(float(value), SEEN)
    if isinstance(value, list):
        return tuple(cell(one, reasons) for one in value) or None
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
    return (tuple(own_cell(one) for one in value) or None) if isinstance(value, list) else cell(value, [])


HAS_GAME = True


def is_unread(value):
    """Whether ours lacks the game's files here, in a comparison whose program was given none."""
    return not HAS_GAME and says_unread(value)


def says_unread(value):
    return isinstance(value, tuple) and any(isinstance(one, tuple) and says_unread(one) or isinstance(one, str) and UNREAD.search(one) for one in value) or isinstance(value, str) and bool(UNREAD.search(value))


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


def sums_at(hour, row):
    """A sum that a rate raises is kept as it stood when the rate changed last (`since`). Both sides say what it is at the hour, and may
    name another such hour: the app takes one an hour later where a rate begins."""
    since = row.get("since")
    if not isinstance(since, float) or not any(name.startswith("banked:") for name in row):
        return row
    row = {name: held for name, held in row.items() if name != "since"}
    for name in [name for name in row if name.startswith("banked:")]:
        rate = row.get(name.removeprefix("banked:"))
        if isinstance(rate, float) and isinstance(row[name], float):
            row[name] += rate * 100_000 * (hour - since)
    return row


class Found:
    """What differs in one answer, by what it is; and how many cells wait for the game's files, by column."""

    def __init__(self, dataset):
        self.dataset = dataset
        self.wrong, self.unread, self.left_to_the_chart = collections.defaultdict(list), collections.Counter(), 0

    def note(self, what, where, own, other):
        self.wrong[what].append((where, own, other))

    def cells(self, where, ours, theirs):
        for name, other in theirs.items():
            own = ours.get(name, "no such column")
            if own == other or name == "name" and other == NAMELESS or (self.dataset, name) in DECIDED:
                continue
            # A picture that does not apply is no picture: ours has no words beside pictures, and the app draws none.
            if own is None and name.endswith("art") and isinstance(other, tuple) and other[0][0] == "notApplicable":
                continue
            if self.dataset in ("naval.losses", "naval.sunk-classes") and isinstance(other, tuple) and other[0] == ("atLeast", own) and set(other[-1].split(MONTH_DOUBTED)) <= {"", " "}:
                continue
            if is_unread(own) or not HAS_GAME and own is None and (isinstance(other, str) and ("/" in other or other.startswith(("#", "series ")))):
                self.unread[name] += 1
            else:
                self.note(f"column {name}", where, own, other)


def is_faulty_row(dataset, key, side, other, named):
    """Rows that one side has alone because of a fault of the app that the lead has said yes to (charts.toml, F2.toml). `side`: the rows of who has it,
    `other`: those of the other one, `named`: what the app itself calls the ideas of countries at the hour (`politics.active-ideas`)."""
    if dataset == "politics.idea-names" and "/" in key:
        tag, _, idea = key.partition("/")
        idea = "#" + idea.partition("@")[0]
        return side[key] == side.get(idea) == other.get(idea) or named.get((tag, idea)) == side[key]["name"] is not None
    if dataset == "politics.power-spending" and key.count("/") == 2:
        owner, _, part = key.split("/")
        return any(held.startswith(f"{owner}/") and held.endswith(f"/{part}") for held in other)
    return False


def amount(cell):
    """The figure in a cell, whatever is said beside it, and what is said."""
    if isinstance(cell, tuple):
        return next((held for kind, held in (one for one in cell if isinstance(one, tuple)) if isinstance(held, float)), None), cell[-1]
    return cell, None


def ships_counted_again(ours, theirs, naval):
    """The countries whose sunk ships the app counts again after a load (charts.toml): ours is what the app's own naval.losses says. By country
    how much more the app has, of ships and of IC. Every row above and below has to differ by just that."""
    again = {}
    for key, row in theirs.items():
        owner, _, part = key.partition("/")
        if part != "sunk-ships" or key not in ours:
            continue
        (own, _), (other, _) = amount(ours[key]["value"]), amount(row["value"])
        if own != other and own == naval.get(owner):
            again[owner] = {name: amount(row[name])[0] - amount(ours[key][name])[0] for name in ("value", "ic") if amount(row[name])[0] is not None and amount(ours[key][name])[0] is not None}
    return again


def is_counted_again(again, key, name, own, other):
    owner, _, part = key.partition("/")
    if name not in again.get(owner, {}) or part and not part.startswith("sunk-ships"):
        return False
    (mine, why), (theirs, why2) = amount(own), amount(other)
    return why == why2 and None not in (mine, theirs) and (theirs > mine if part.count("/") else abs(theirs - mine - again[owner][name]) < 0.001)


def ships_lost(path):
    """How many ships each country lost by the app's own naval.losses at an hour."""
    if not path.is_file() or not (text := path.read_text(encoding="utf-8")).startswith("{"):
        return {}
    reply = json.loads(text)
    at = 1 + [column["key"] for column in reply["columns"]].index("lost:ships")
    return {row[0]: float(row[1 + at]) for row in reply["readings"][0].get("rows", []) if isinstance(row[1 + at], (int, float))}


def active_names(path):
    """What `politics.active-ideas` of the app calls the ideas of each country at an hour, by tag and idea."""
    if not path.is_file():
        return {}
    text = path.read_text(encoding="utf-8")
    if not text.startswith("{"):
        return {}
    reply = json.loads(text)
    return {(row[0][:3], "#" + row[0].partition("/")[2].partition("@")[0]): row[1] for row in reply["readings"][0].get("rows", [])}


def differences(hour, ours, theirs, free, named, naval):
    out = Found(json.loads(theirs)["dataset"] if theirs.startswith("{") else "")
    if not theirs.startswith("{") or not ours.startswith("{"):
        if theirs.startswith("{") or ours.startswith("{"):
            out.note("refused by one side", "", ours[:200], theirs[:200])
        elif not theirs.endswith(f": {ours}"):
            out.note("refused in other words", "", ours[:200], theirs[:200])
        return out
    ours, theirs = json.loads(ours), json.loads(theirs)
    if "occurrences" in theirs:
        (gaps, rows), (gaps2, rows2) = own_log(ours), app_log(theirs)
        # Both replies hold what began in the asked hour alone; the first hour of a line behind a load has that of the load's hour too.
        gaps = [gap for gap in gaps if gap[0] <= hour <= gap[1]]
        if gaps != gaps2:
            out.note("gaps", "", [gap for gap in gaps if gap not in gaps2][:3], [gap for gap in gaps2 if gap not in gaps][:3])
        if len(rows) != len(rows2):
            out.note("how many rows", "", len(rows), len(rows2))
        for at in sorted(rows.keys() & rows2.keys()):
            own, other = rows[at], rows2[at]
            for name, place in (("id", 0), ("born", 1), ("amended", 2)):
                if own[place] != other[place] and (out.dataset, name) not in NOT_A_NUMBER:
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
        by_part, seen = {}, set()
        for key, cells in own.items():
            slot, _, part = key.rpartition("#")[2].partition(":")
            if slot.isdigit():
                by_part[int(slot), int(part or 0)] = cells
        for key, row in rows.items():
            # A row that is no country's has no slot: a faction is found by its number.
            mine = by_part.get((int(row["key"]), 0) if row["slot"] is None else (int(row["slot"]), int(row["part"] or 0)))
            names = [name for name in figures if row[name] is not None or mine and mine.get(name) is not None]
            if mine is None:
                out.note("rows of the app alone", key, None, {name: row[name] for name in names})
                continue
            seen.add((int(row["key"]), 0) if row["slot"] is None else (int(row["slot"]), int(row["part"] or 0)))
            for name in names:
                held = mine.get(name, "no such column")
                if held != row[name] and not is_unread(held):
                    out.note(f"figure {name}", key, held, row[name])
            # Ours gives a chart's line its name, colour and flag only when it is drawn.
            out.left_to_the_chart += sum(row[name] is not None for name in ("name", "paint", "art") if name in row)
        for place in by_part.keys() - seen:
            out.note("rows of ours alone", "%d:%d" % place, {name: by_part[place].get(name) for name in figures}, None)
        return out
    if own and all(key.startswith("#") for key in own) and any(re.match(r"[A-Z0-9]{3}#", key) for key in rows):
        # Lines of a chart: ours leaves the country's name, colour and flag to the chart.
        out.left_to_the_chart += sum(row[name] is not None for row in rows.values() for name in ("name", "paint", "art") if name in row)
        rows = {key[key.index("#"):]: {name: held for name, held in row.items() if name not in ("name", "paint", "art")} for key, row in rows.items()}
    for key in rows.keys() - own.keys():
        # Three tables of the app list places that are only kept free for a country, as the recorder stored them.
        if not (out.dataset in KEPT_FREE and is_kept_free(key, free) or is_faulty_row(out.dataset, key, rows, own, named)):
            out.note("rows of the app alone", key, None, rows[key])
    for key in own.keys() - rows.keys():
        if not is_faulty_row(out.dataset, key, own, rows, named):
            out.note("rows of ours alone", key, own[key], None)
    order, order2 = [key for key in own if key in rows], [key for key in rows if key in own]
    if order != order2:
        at = next(at for at, (left, right) in enumerate(zip(order, order2)) if left != right)
        out.note("order", at, order[at:at + 4], order2[at:at + 4])
    if ours["breakdown"] and is_unread(ours["breakdown"]):
        rows = {key: {name: held for name, held in row.items() if not name.startswith("part:")} for key, row in rows.items()}
    again = ships_counted_again(own, rows, naval) if out.dataset == "production.losses" else {}
    for key in order2:
        mine, other = sums_at(hour, own[key]), sums_at(hour, rows[key])
        out.cells(key, mine, {name: held for name, held in other.items() if not is_counted_again(again, key, name, mine.get(name), held)})
    return out


def holds_something(reply):
    """Whether a reply of the app has rows, spans or occurrences: two empty ones are equal and prove nothing."""
    if not reply.startswith("{"):
        return False
    reply = json.loads(reply)
    return bool(reply["readings"][0].get("rows") if "readings" in reply else reply.get("occurrences") or reply.get("runs"))


def is_kept_free(key, free):
    slot = re.match(r"[A-Z0-9]{3}#(\d+)(/|$)", key) or re.match(r"\?>(\d+)>", key)
    return bool(slot) and int(slot[1]) in free


def kept_free(rust, history):
    """The places that hold no country, by the hours of a history: those of 1 to 439 that `world.holders` does not list."""
    folder = rust / f"world.holders[appearance=latest]@{history}"
    if not folder.is_dir():
        return {}
    held = {path.name: {int(float(row[5])) for row in json.loads(path.read_text(encoding="utf-8"))["readings"][0].get("rows", [])} for path in folder.iterdir()}
    return {name: set(range(1, 1000)) - slots for name, slots in held.items()}


def place_of(ours, name):
    """Where ours is. A dataset with too many ways to ask it for all of them stands under the app's bare name with every choice left alone, and
    under ours with the choices spelled out."""
    title, _, history = name.rpartition("@")
    if "[" in title or (ours / name).is_dir():
        return ours / name
    return next(iter(ours.glob(f"{title}[[]*@{history}")), ours / name)


def main():
    asked = argparse.ArgumentParser(usage=__doc__)
    asked.add_argument("ours", type=pathlib.Path)
    asked.add_argument("rust", type=pathlib.Path)
    asked.add_argument("--instead", type=pathlib.Path, help="replies of the app made with --every-hour on: they stand for those of the same name")
    asked.add_argument("--show", type=int, default=2)
    asked.add_argument("--only", default="")
    asked.add_argument("--no-game", action="store_true", help="ours was made by a program without the game's files (`replies .. -`)")
    asked = asked.parse_args()
    global HAS_GAME
    HAS_GAME = not asked.no_game
    left = 0
    sys.stdout.reconfigure(encoding="utf-8")
    equal, wrong, absent, empty, waiting, free = 0, 0, [], [], collections.Counter(), {}
    for folder in sorted(path for path in asked.rust.iterdir() if path.is_dir() and path.name.startswith(asked.only)):
        history = folder.name.rpartition("@")[2]
        free.setdefault(history, kept_free(asked.rust, history))
        found, unread, answers, same, full, lacking = collections.defaultdict(list), collections.Counter(), 0, 0, 0, []
        for path in sorted(folder.iterdir()):
            mine = place_of(asked.ours, folder.name) / path.name
            if not mine.is_file():
                lacking.append(path.stem)
                continue
            answers += 1
            better = asked.instead and asked.instead / folder.name / path.name
            theirs = (better if better and better.is_file() else path).read_text(encoding="utf-8")
            naval = ships_lost(asked.rust / f"naval.losses[period=running]@{history}" / path.name) if folder.name.startswith("production.losses") else {}
            named = active_names(asked.rust / f"politics.active-ideas@{history}" / path.name) if folder.name.startswith("politics.idea-names") else {}
            one = differences(int(path.stem), mine.read_text(encoding="utf-8"), theirs, free[history].get(path.name, set()), named, naval)
            full += holds_something(theirs)
            same += not one.wrong
            unread.update(one.unread)
            left += one.left_to_the_chart
            for what, places in one.wrong.items():
                found[what] += [(path.stem, *place) for place in places]
        waiting.update(unread)
        if lacking:
            absent.append(folder.name + (f" (at {', '.join(lacking)})" if answers else ""))
        if not answers or lacking and not found:
            continue
        if not found:
            equal += 1
            if not full:
                empty.append(folder.name)
        else:
            wrong += 1
            print(f"{folder.name}: {same} of {answers} answers equal")
            for what, places in found.items():
                print(f"    {what}: {len(places)}")
                for hour, where, own, other in places[:asked.show]:
                    print(f"        {hour} {where}\n            ours {str(own)[:300]}\n            app  {str(other)[:300]}")
    if asked.no_game:
        print(f"not compared, because the program has no game: {sum(waiting.values())} cells, {dict(waiting.most_common(12))}")
    if left:
        print(f"not compared: {left} names, colours and flags of lines of charts, which ours gives when a chart is drawn")
    if empty:
        print(f"equal, but empty on both sides at every hour, so nothing is shown: {len(empty)}: {' '.join(empty)}")
    print(f"{equal} equal, {wrong} differ, {len(absent)} not answered by ours: {' '.join(absent)}")
    return 1 if wrong or absent else 0


sys.exit(main())
