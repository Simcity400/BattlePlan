"""charts.py OURS RUST [--show N] [--only NAME]: what every dataset answers, held against the replies of the Rust app.

OURS is what `parity_charts replies` wrote, RUST what `reference answers --full on` wrote: DATASET[NAME=CHOICE,..]@BRANCH/HOUR.json.
Rows are found by their keys and columns by theirs, those of charts by the country's slot; reasons are compared as words. With
`--no-game` a name, a colour or a picture that ours cannot know without the game's files is counted and not compared; else it is a difference. A line for each dataset: in how many answers
nothing differs, and else which columns do, with the first rows that show it; the equal ones that hold nothing are named. An hour that the app
answered and ours did not write is not answered, whatever the other hours say. Exit 1 when anything differs or is not answered."""
import argparse
import collections
import hashlib
import json
import pathlib
import re
import sys

SEEN = 9
UNREAD = re.compile(r"game content|^Country identities are read only|no game$|^Line battalions and support companies cannot be told apart|^The recording's names do not hold how")
DECIDED = {("production.produced-models", "payload")}   # made from the figure columns when somebody asks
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
    return None, notes, {row[0]: {name: cell(held, reasons) for name, held in zip(names, row[1:], strict=True)} for row in reading["rows"]}


def app_log(reply):
    """The gaps, and each occurrence by its position: its hours, its cells and those of the rows below it."""
    reasons = reply["reasons"]
    gaps = [(gap["first"]["hour"], gap["last"]["hour"], gap["kind"], reasons[gap["reason"]]) for gap in reply["gaps"]]
    keys = [column["key"] for column in reply["columns"]]

    def line(cells):
        return {name: cell(held, reasons) for name, held in zip(keys, cells, strict=True)}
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
        self.wrong, self.unread = collections.defaultdict(list), collections.Counter()

    def note(self, what, where, own, other):
        self.wrong[what].append((where, own, other))

    def cells(self, where, ours, theirs):
        for name, other in theirs.items():
            if (self.dataset, name) in DECIDED or name == "name" and other == NAMELESS:
                continue
            if name not in ours:
                self.note(f"column {name}", where, "no such column", other)
                continue
            own = ours[name]
            if type(own) is type(other) and own == other:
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
        prefix, suffix = f"{owner}/", f"/{part}"
        all_side = [held for held in side if held.startswith(prefix) and held.endswith(suffix)]
        all_other = [held for held in other if held.startswith(prefix) and held.endswith(suffix)]
        if len(all_side) >= 2 and len(all_other) == 1:
            multi_keys, multi, single_key, single = all_side, side, all_other[0], other
        elif len(all_other) >= 2 and len(all_side) == 1:
            multi_keys, multi, single_key, single = all_other, other, all_side[0], side
        else:
            return False
        data_cells = lambda row: {name: value for name, value in row.items() if name != "name" and (dataset, name) not in DECIDED}
        single_row = single[single_key]
        if not any(data_cells(multi[left]) == data_cells(single_row) for left in multi_keys):
            return False
        # Every colliding row must match the surviving row's identity (owner, part, name when present) and have its own parent subtotal verified.
        for left in multi_keys:
            row = multi[left]
            for id_col in ("owner", "part", "name"):
                if id_col in single_row and id_col in row and row[id_col] != single_row[id_col]:
                    return False
            seg = left.split("/")[1]
            p_name = row.get("parent") if isinstance(row.get("parent"), str) and row.get("parent") else None
            if p_name and seg != p_name:
                return False

        def find_parent(row_key, row):
            p_name = row.get("parent") if isinstance(row.get("parent"), str) and row.get("parent") else None
            if p_name:
                direct = f"{owner}/{p_name}"
                if direct in single:
                    return direct, p_name
                by_part = next((k for k, r in single.items() if k.startswith(f"{owner}/") and r.get("part") == p_name), None)
                if by_part is not None:
                    return by_part, p_name
            seg_key = f"{owner}/{row_key.split('/')[1]}"
            if not p_name and seg_key in single:
                return seg_key, row_key.split("/")[1]
            if owner in single:
                return owner, None
            return None, None

        parents_to_check = {}
        for left in multi_keys:
            pk, p_label = find_parent(left, multi[left])
            if pk is None:
                if data_cells(multi[left]) != data_cells(single_row):
                    return False
                continue
            parents_to_check[pk] = p_label
        if not parents_to_check:
            return all(data_cells(multi[left]) == data_cells(single_row) for left in multi_keys)
        for parent_key, p_label in parents_to_check.items():
            parent_row = single[parent_key]
            if parent_key == owner:
                is_child = lambda k, r: k.startswith(f"{owner}/") and k.count("/") == 2 and (not r.get("part") or r.get("part") != k.split("/")[-1] or k.split("/")[1] != "advisors" or not str(r.get("part")).startswith("advisor:"))
            else:
                child_prefix = f"{parent_key}/"
                cat = p_label or parent_key.split("/", 1)[1]
                is_child = lambda k, r, cp=child_prefix, c=cat: k.startswith(f"{owner}/") and k.count("/") == 2 and (k.startswith(cp) or r.get("parent") == c)
            if "last" in parent_row:
                lasts = [row.get("last") for k, row in multi.items() if is_child(k, row)]
                # Chart numbers, including hours, have been normalised to floats.
                if not lasts or any(not isinstance(h, float) or not h.is_integer() or h <= 0 for h in lasts):
                    return False
                if max(lasts) != parent_row["last"]:
                    return False
            checked = False
            for col, pval in parent_row.items():
                if col in ("name", "last", "since", "owner", "part", "parent", "paint", "art", "composition") or (dataset, col) in DECIDED:
                    continue
                pnum, _ = amount(pval)
                if not isinstance(pnum, (int, float)) or isinstance(pnum, bool):
                    continue
                if not any(isinstance(amount(multi[left].get(col))[0], (int, float)) and not isinstance(amount(multi[left].get(col))[0], bool) for left in multi_keys):
                    continue
                checked = True
                total = 0.0
                for child_key, child_row in multi.items():
                    if child_key == parent_key:
                        continue
                    if is_child(child_key, child_row):
                        cnum, _ = amount(child_row.get(col))
                        if isinstance(cnum, (int, float)) and not isinstance(cnum, bool):
                            total += float(cnum)
                if abs(total - float(pnum)) > 1e-4:
                    return False
            if not checked:
                return False
        return True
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


def active_names(path, history=None, hour=None):
    """What `politics.active-ideas` of the app calls the ideas of each country at an hour, by tag and idea."""
    if not path.is_file():
        raise ValueError(f"{path} is missing")
    text = path.read_text(encoding="utf-8")
    if not text.startswith("{"):
        raise ValueError(f"{path} is not a JSON reply")
    reply = json.loads(text, object_pairs_hook=unique)
    if reply.get("truncated"):
        raise ValueError(f"{path} is truncated")
    if history is not None and hour is not None:
        check_out = Found("politics.active-ideas")
        check_request(check_out, f"politics.active-ideas@{history}", int(hour), reply)
        if check_out.wrong:
            raise ValueError(f"{path} does not match politics.active-ideas@{history} hour {hour}: {dict(check_out.wrong)}")
    readings = reply.get("readings")
    if not isinstance(readings, list) or len(readings) != 1:
        raise ValueError(f"{path} must have exactly one reading")
    if hour is not None:
        r_hour = readings[0].get("hour") if isinstance(readings[0], dict) else None
        got_hour = r_hour.get("hour") if isinstance(r_hour, dict) else r_hour
        if type(got_hour) is not int or got_hour != int(hour):
            raise ValueError(f"{path} reading hour {got_hour!r} != {int(hour)}")
    return {(row[0][:3], "#" + row[0].partition("/")[2].partition("@")[0]): row[1] for row in readings[0].get("rows", [])}


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate field {key}")
        result[key] = value
    return result


def check_keys(out, side, keys):
    for key, count in collections.Counter(keys).items():
        if count > 1:
            out.note(f"duplicate {side}", key, count, 1)


def differences(hour, ours, theirs, free, named, naval, request=None):
    out = Found("")
    try:
        compare(out, hour, ours.strip(), theirs.strip(), free, named, naval, request)
    except (LookupError, TypeError, ValueError, AttributeError) as trouble:
        out.note("invalid answer", hour, str(trouble), "complete reply")
    return out


def check_request(out, request, hour, answer):
    """The app spells out the default strength choices and sorts parameters in its instance."""
    folder, _, branch = request.rpartition("@")
    dataset, _, choices = folder.partition("[")
    expected = choices.removesuffix("]").split(",") if choices else []
    if dataset == "wars.faction-strength":
        defaults = ["count=free", "measure=factories", "rule=controlled", "territoryMeasure=states"]
        keys = {option.partition("=")[0] for option in expected}
        expected.extend(option for option in defaults if option.partition("=")[0] not in keys)
    instance = dataset + ("?" + "&".join(sorted(expected)) if expected else "")
    for name, given, wanted in (("dataset", answer["dataset"], dataset), ("instance", answer["instance"], instance),
                                ("branch", answer["branch"], int(branch)), ("hour", answer["to"]["hour"], hour)):
        if type(given) is not type(wanted) or given != wanted:
            out.note(f"reference {name}", request, given, wanted)


def compare(out, hour, ours, theirs, free, named, naval, request=None):
    if not ours or not theirs:
        out.note("empty answer", hour, bool(ours), bool(theirs))
        return
    if not theirs.startswith("{") or not ours.startswith("{"):
        if theirs.startswith("{") or ours.startswith("{"):
            out.note("refused by one side", "", ours[:200], theirs[:200])
        elif theirs != ours and not theirs.endswith(f": {ours}"):
            out.note("refused in other words", "", ours[:200], theirs[:200])
        else:
            out.note("both refused", hour, ours[:200], theirs[:200])
        return out
    ours, theirs = (json.loads(text, object_pairs_hook=unique) for text in (ours, theirs))
    out.dataset = theirs["dataset"]
    if request is not None:
        check_request(out, request, hour, theirs)
    if ours.get("truncated"):
        out.note("truncated reply", hour, True, False)
    if theirs.get("truncated"):
        out.note("truncated reference", hour, True, False)
    if "readings" in theirs and len(theirs["readings"]) != 1:
        out.note("readings for a single hour", hour, len(theirs["readings"]), 1)
        return
    if not (theirs["readings"][0].get("rows") if "readings" in theirs else theirs.get("occurrences") or theirs.get("runs")):
        out.note("empty reference answer", hour, "no rows to verify", "populated answer")
    check_keys(out, "reference column", (column["key"] for column in theirs.get("columns", [])))
    if "occurrences" in theirs:
        positions = [row["position"] for row in ours["occurrences"]]
        expected = [row["position"] for row in theirs["occurrences"]]
        check_keys(out, "log position", positions)
        check_keys(out, "reference log position", expected)
        if positions != expected:
            for place in set(expected) - set(positions):
                out.note("missing log position", place, None, place)
            for place in set(positions) - set(expected):
                out.note("extra log position", place, place, None)
            if set(positions) == set(expected):
                out.note("log order", hour, positions, expected)
        (gaps, rows), (gaps2, rows2) = own_log(ours), app_log(theirs)
        # Both replies hold what began in the asked hour alone; the first hour of a line behind a load has that of the load's hour too.
        gaps = [gap for gap in gaps if gap[0] <= hour <= gap[1]]
        if gaps != gaps2:
            out.note("gaps", "", [gap for gap in gaps if gap not in gaps2][:3], [gap for gap in gaps2 if gap not in gaps][:3])
        if len(rows) != len(rows2):
            out.note("how many rows", "", len(rows), len(rows2))
        for side, reply, indexed in (("ours", ours, rows), ("app", theirs, rows2)):
            if len(indexed) != len(reply["occurrences"]):
                out.note("duplicate positions", side, len(reply["occurrences"]), len(indexed))
        for at in sorted(rows.keys() ^ rows2.keys()):
            out.note("rows of one side alone", at, rows.get(at), rows2.get(at))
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
        runs = [tuple(run) for run in ours["runs"] if run[4] is None or run[4] >= hour]
        runs2 = [tuple(run) for run in theirs["runs"]]
        check_keys(out, "span", runs)
        check_keys(out, "reference span", runs2)
        if runs != runs2:
            out.note("spans", hour, runs, runs2)
        gaps = [(gap["first"], gap["last"], gap["kind"], gap["reason"]) for gap in ours["gaps"] if gap["last"] is None or gap["last"] >= hour]
        gaps2 = [(gap["first"]["hour"], gap["last"] and gap["last"]["hour"], gap["kind"], theirs["reasons"][gap["reason"]]) for gap in theirs["gaps"]]
        if gaps != gaps2:
            out.note("gaps", "", gaps[:3], gaps2[:3])
        return out
    check_keys(out, "row", (row[0] for row in ours["rows"]))
    check_keys(out, "reference row", (row[0] for row in theirs["readings"][0].get("rows", [])))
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
                address = int(slot), int(part or 0)
                if address in by_part:
                    out.note("duplicate slot", key, address, None)
                by_part[address] = cells
            else:
                out.note("invalid slot", key, slot, "number")
        ordered = []
        for key, row in rows.items():
            # A row that is no country's has no slot: a faction is found by its number.
            address = (int(row["key"]), 0) if row["slot"] is None else (int(row["slot"]), int(row["part"] or 0))
            ordered.append(address)
            mine = by_part.get(address)
            if mine is None:
                out.note("rows of the app alone", key, None, {name: row[name] for name in figures})
                continue
            seen.add(address)
            out.cells(key, mine, {name: row[name] for name in figures})
            details = {name: row[name] for name in ("name", "paint", "art") if name in row}
            out.cells(key, mine, details)
        check_keys(out, "reference slot", ordered)
        if list(by_part) != ordered:
            out.note("slot order", hour, list(by_part), ordered)
        for place in by_part.keys() - seen:
            out.note("rows of ours alone", "%d:%d" % place, {name: by_part[place].get(name) for name in figures}, None)
        return out
    if own and all(key.startswith("#") for key in own) and any(re.match(r"[A-Z0-9]{3}#", key) for key in rows):
        check_keys(out, "reference slot", (key[key.index("#"):] for key in rows))
        rows = {key[key.index("#"):]: row for key, row in rows.items()}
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
    """Both exporters name their choices explicitly, including the default faction strength."""
    return ours / name


def hour_plan(file):
    expected = {}
    for line in file.read_text(encoding="utf-8").splitlines():
        hour, size, digest = line.split("\t")
        if hour in expected:
            raise ValueError(f"{file}: duplicate hour {hour}")
        expected[hour] = (int(size), digest)
    return expected


def replacements(root, prefix):
    """A second export can cover a subset, but must account for every file it substitutes."""
    if not root:
        return {}
    listed = (root / "asked.txt").read_text(encoding="utf-8").splitlines()
    if not listed or len(set(listed)) != len(listed):
        raise ValueError("empty or duplicate replacement dataset plan")
    actual = {path.name for path in root.iterdir() if path.is_dir() and path.name.startswith(prefix)}
    if actual != {name for name in listed if name.startswith(prefix)}:
        raise ValueError("replacement datasets disagree with asked.txt")
    plans = {}
    for name in actual:
        expected = hour_plan(root / f"{name}.txt")
        if not expected or set(expected) != {p.stem for p in (root / name).glob("*.json")}:
            raise ValueError(f"{name}: missing or unplanned replacement hours")
        plans[name] = expected
    return plans


def main():
    asked = argparse.ArgumentParser(usage=__doc__)
    asked.add_argument("ours", type=pathlib.Path)
    asked.add_argument("rust", type=pathlib.Path)
    asked.add_argument("--instead", type=pathlib.Path, help="replies of the app made with --every-hour on: they stand for those of the same name")
    asked.add_argument("--hours", type=pathlib.Path, help="optional branch-hour file; every listed hour for a branch must be present in each dataset of that branch")
    asked.add_argument("--show", type=int, default=2)
    asked.add_argument("--only", default="")
    asked.add_argument("--no-game", action="store_true", help="ours was made by a program without the game's files (`replies .. -`)")
    asked = asked.parse_args()
    global HAS_GAME
    HAS_GAME = not asked.no_game
    sys.stdout.reconfigure(encoding="utf-8")
    equal, wrong, absent, waiting, free = 0, 0, [], collections.Counter(), {}
    folders = {path.name for root in (asked.rust, asked.ours) for path in root.iterdir()
               if path.is_dir() and path.name.startswith(asked.only)}
    plan = asked.rust / "asked.txt"
    if plan.is_file():
        listed = [name for name in plan.read_text(encoding="utf-8").splitlines() if name.startswith(asked.only)]
        if len(set(listed)) != len(listed):
            print("duplicate dataset in asked.txt")
            return 1
        folders.update(listed)
    try:
        alternate = replacements(asked.instead, asked.only)
    except (OSError, ValueError) as wrong_plan:
        print(f"invalid replacement: {wrong_plan}")
        return 1
    if alternate.keys() - folders:
        print("unplanned replacement datasets", sorted(alternate.keys() - folders))
        return 1
    if not folders:
        print("no reference datasets matched")
        return 1
    required_hours = collections.defaultdict(set)
    if asked.hours is not None:
        for line in asked.hours.read_text(encoding="utf-8").splitlines():
            parts = line.split()
            if len(parts) == 2:
                required_hours[parts[0]].add(parts[1])
    for name in sorted(folders):
        folder = asked.rust / name
        history = folder.name.rpartition("@")[2]
        if history not in free:
            free[history] = kept_free(asked.rust, history)
        found, unread, answers, same, lacking = collections.defaultdict(list), collections.Counter(), 0, 0, []
        planned = set(folder.glob("*.json")) | {folder / path.name for path in place_of(asked.ours, name).glob("*.json")}
        planned.update(folder / f"{hr}.json" for hr in required_hours.get(history, ()))
        hours = folder.parent / f"{folder.name}.txt"
        ours_hours = asked.ours / f"{folder.name}.txt"
        expected = {}
        if hours.exists():
            try:
                expected = hour_plan(hours)
            except ValueError as wrong_plan:
                print(wrong_plan)
                return 1
            planned.update(folder / f"{hour}.json" for hour in expected)
        elif plan.is_file():
            lacking.append("reference hour list")
        if ours_hours.exists():
            try:
                planned.update(folder / f"{hour}.json" for hour in hour_plan(ours_hours))
            except ValueError as wrong_plan:
                print(wrong_plan)
                return 1
        for path in sorted(planned):
            if not path.is_file():
                lacking.append(f"{path.stem} in reference")
                continue
            data = path.read_bytes()
            if hours.exists():
                if expected.get(path.stem) != (len(data), hashlib.sha256(data).hexdigest()):
                    lacking.append(f"{path.stem} not in reference plan or changed")
                    continue
            mine = place_of(asked.ours, folder.name) / path.name
            if not mine.is_file():
                lacking.append(f"{path.stem} in ours")
                continue
            if path.stem in alternate.get(name, {}):
                data = (asked.instead / name / path.name).read_bytes()
                if alternate[name][path.stem] != (len(data), hashlib.sha256(data).hexdigest()):
                    lacking.append(f"{path.stem} replacement changed")
                    continue
            answers += 1
            theirs = data.decode("utf-8")
            naval = ships_lost(asked.rust / f"naval.losses[period=running]@{history}" / path.name) if folder.name.startswith("production.losses") else {}
            named = {}
            if folder.name.startswith("politics.idea-names"):
                active = asked.rust / f"politics.active-ideas@{history}" / path.name
                if not active.is_file():
                    lacking.append(f"{path.stem} needs politics.active-ideas@{history}")
                    continue
                active_plan_file = asked.rust / f"politics.active-ideas@{history}.txt"
                if active_plan_file.is_file():
                    active_expected = hour_plan(active_plan_file)
                    active_bytes = active.read_bytes()
                    if active_expected.get(path.stem) != (len(active_bytes), hashlib.sha256(active_bytes).hexdigest()):
                        lacking.append(f"{path.stem} politics.active-ideas@{history} not in plan or changed")
                        continue
                try:
                    named = active_names(active, history, int(path.stem))
                except (ValueError, KeyError, IndexError) as trouble:
                    lacking.append(f"{path.stem} invalid politics.active-ideas@{history}: {trouble}")
                    continue
            one = differences(int(path.stem), mine.read_text(encoding="utf-8"), theirs, free[history].get(path.name, set()), named, naval, name)
            same += not one.wrong
            unread.update(one.unread)
            for what, places in one.wrong.items():
                found[what] += [(path.stem, *place) for place in places]
        waiting.update(unread)
        if not planned or lacking:
            absent.append(folder.name + (f" (at {', '.join(lacking)})" if lacking else " (no hours)"))
        if not answers or lacking and not found:
            continue
        if not found:
            equal += 1
        else:
            wrong += 1
            print(f"{folder.name}: {same} of {answers} answers equal")
            for what, places in found.items():
                print(f"    {what}: {len(places)}")
                for hour, where, own, other in places[:asked.show]:
                    print(f"        {hour} {where}\n            ours {str(own)[:300]}\n            app  {str(other)[:300]}")
    if asked.no_game:
        print(f"not compared, because the program has no game: {sum(waiting.values())} cells, {dict(waiting.most_common(12))}")
    print(f"{equal} equal, {wrong} differ, {len(absent)} incomplete: {' '.join(absent)}")
    return 1 if wrong or absent or not equal else 0


if __name__ == "__main__":
    sys.exit(main())
