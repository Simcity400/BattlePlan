"""Holds what `parity_charts_gaps rows` printed against the app's own replies (`reference answers --only DATASET --full on`), and what each view asks
against the reads in the app's source.

    charts-gaps.py rows OURS REPLIES [--wrong N]     REPLIES: a folder DATASET/DATASET[..]@BRANCH/HOUR.json for each dataset
    charts-gaps.py asks OURS READS                   both: KIND/VIEW TAB NAMES"""
import decimal
import json
import pathlib
import sys


def cell(value, scale, reasons):
    if value is None:
        return "-"
    if isinstance(value, dict):
        kind, amount = next((key, own) for key, own in value.items() if key != "reason")
        if "reason" not in value:
            return f"{kind}|{reasons[amount]}"
        return f"{kind}|{units(amount, scale)}|{reasons[value['reason']]}"
    return units(value, scale)


def units(amount, scale):
    if scale == "-":
        return str(amount)
    exact = decimal.Decimal(amount).scaleb(int(scale))
    return str(int(exact)) if exact == int(exact) else f"{exact} is no whole number"


def text(value, reasons):
    if isinstance(value, dict):
        return "!" + reasons[next(iter(value.values()))]
    return value or ""


def rows(ours, replies):
    seen, hours, held, wrong, names = {}, 0, 0, [], 0
    lines = ours.read_text(encoding="utf-8").split("\n")
    ends = [line for line in lines if line.startswith("= ")]
    bad_ends = [line for line in ends if not line.endswith(" 0 do not") or line.split()[2] != line.split()[4]]
    for block in "\n".join(line for line in lines if not line.startswith(("= ", "~ "))).removeprefix("@ ").split("\n@ "):
        head, *body = block.rstrip("\n").split("\n")
        title, hour = head.replace("&", ",").rsplit(" ", 1)
        title = title.replace("[]", "")
        name = title.split("[")[0].split("@")[0]
        reply = json.loads((replies / name / title / f"{hour}.json").read_text(encoding="utf-8"), parse_float=decimal.Decimal)
        reading, reasons = reply["readings"][0], reply["reasons"]
        hours += 1
        count = seen.setdefault(name, [0, 0])
        count[0] += 1
        if body and body[0].startswith("missing "):
            said = [reasons[own] for own in reading.get("notes", {}).get("missing", {}).values()]
            if reading.get("rows") or said != [body[0][8:]]:
                wrong.append(f"{title} {hour}: ours {body[0]!r}, the app {json.dumps(reading, default=str)[:200]}")
            continue
        if "missing" in reading.get("notes", {}):
            wrong.append(f"{title} {hour}: ours has {len(body)} rows, the app {json.dumps(reading, default=str)[:200]}")
            continue
        places = {"name": 1} | {column["key"]: at + 2 for at, column in enumerate(reply["columns"])}
        # A dataset of players calls its rows by the slot alone, and the command line puts the tag before it (`world.countries`).
        is_named = name in ("players.apm", "players.player-apm")
        theirs = {(row[0][row[0].index("#"):] if is_named else row[0]): row for row in reading.get("rows", [])}
        mine = {}
        for line in body:
            key, *cells = line.split("\t")
            mine[key] = cells
        if list(mine) != list(theirs):
            wrong.append(f"{title} {hour}: rows {list(mine)[:6]} against {list(theirs)[:6]} ({len(mine)}, {len(theirs)})" + ("" if set(mine) != set(theirs) else ", in another order"))
        for key in mine.keys() & theirs.keys():
            count[1] += 1
            for own in mine[key]:
                place, value = own.split("=", 1)
                number, scale = place.split(":")
                other = theirs[key][places[number]]
                other = text(other, reasons) if scale == "-" else cell(other, scale, reasons)
                held += 1
                if scale == "-" and number == "name" and name != "players.clock":
                    names += 1
                    continue
                if value != other:
                    wrong.append(f"{title} {hour} {key} column {number}: ours {value!r}, the app {other!r}")
    print(f"{hours} answers, {held} cells, {names} names of countries and regions not compared, {len(wrong)} differ; " + ", ".join(f"{name}: {a} answers with {b} rows" for name, (a, b) in seen.items()))
    print(f"lines of temperatures: {len(ends)} hours, {len(bad_ends)} do not end at the rows", *bad_ends[:5])
    print(*[line for line in lines if line.startswith("~ ")], sep="\n")
    print("\n".join(wrong[:40]))
    return bool(wrong or bad_ends) or not hours


def asks(ours, reads):
    own, app = ({line.split("\t")[0]: set(line.split("\t")[1].split()) for line in path.read_text(encoding="utf-8").splitlines() if "\t" in line} for path in (ours, reads))
    lacking = 0
    for view in sorted(own):
        if view not in app:
            print(f"{view}: not among the reads")
        elif app[view] - own[view]:
            lacking += 1
            print(f"{view}: does not ask {' '.join(sorted(app[view] - own[view]))}")
    print(f"{len(own)} views, {lacking} lack something")
    return False


if __name__ == "__main__":
    what, ours, other = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
    sys.exit({"rows": rows, "asks": asks}[what](ours, other))
