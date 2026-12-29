"""Holds what `parity_charts_gaps rows` printed against the app's own replies (`reference answers --only DATASET --full on`), and what each view asks
against the reads in the app's source.

    charts-gaps.py rows OURS REPLIES [--wrong N]     REPLIES: a folder DATASET/DATASET[..]@BRANCH/HOUR.json for each dataset
    charts-gaps.py lines OURS REPLIES                the folders that `parity_f1.main charts` and `reference charts` wrote
    charts-gaps.py asks OURS READS                   both: KIND/VIEW TAB NAMES"""
import collections
import decimal
import hashlib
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


def expected_hours_map(hours_file):
    if hours_file is None:
        return None
    wanted = collections.defaultdict(set)
    for line in pathlib.Path(hours_file).read_text(encoding="utf-8").splitlines():
        parts = line.split()
        if len(parts) == 2:
            wanted[parts[0]].add(parts[1])
    return wanted


def rows(ours, replies, hours_file=None):
    seen, hours, held, wrong, names, refused, absent, seen_keys = {}, 0, 0, [], 0, 0, set(), set()
    lines = ours.read_text(encoding="utf-8").split("\n")
    ends = [line for line in lines if line.startswith("= ")]
    bad_ends = [line for line in ends if not line.endswith(" 0 do not") or line.split()[2] != line.split()[4]]
    body_text = "\n".join(line for line in lines if not line.startswith(("= ", "~ "))).strip()
    blocks = body_text.removeprefix("@ ").split("\n@ ") if body_text else []
    for block in blocks:
        head, *body = block.rstrip("\n").split("\n")
        title, hour = head.replace("&", ",").rsplit(" ", 1)
        title = title.replace("[]", "")
        if (title, hour) in seen_keys:
            wrong.append(f"{title} {hour}: duplicate block in ours")
            continue
        seen_keys.add((title, hour))
        name = title.split("[")[0].split("@")[0]
        if not (replies / name).is_dir():
            absent.add(name)
            continue
        reply_file = replies / name / title / f"{hour}.json"
        if not reply_file.is_file():
            wrong.append(f"{title} {hour}: missing reply {reply_file}")
            continue
        told = reply_file.read_text(encoding="utf-8")
        hours += 1
        count = seen.setdefault(name, [0, 0])
        count[0] += 1
        # An hour that the app refuses altogether has its words in place of a reply.
        if told.startswith("data."):
            refused += 1
            if body != ["missing " + told.strip().split(": ", 1)[1]]:
                wrong.append(f"{title} {hour}: ours {body[:1]}, the app refuses: {told.strip()!r}")
            continue
        reply = json.loads(told, parse_float=decimal.Decimal)
        reading, reasons = reply["readings"][0], reply["reasons"]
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
    # Every reply present in `replies` (and every hour in its manifest/asked.txt or --hours) must be covered by ours.
    wanted = expected_hours_map(hours_file)
    for ds_dir in sorted(p for p in replies.iterdir() if p.is_dir()):
        asked_file = ds_dir / "asked.txt"
        planned_titles = set()
        if asked_file.is_file():
            listed = asked_file.read_text(encoding="utf-8").splitlines()
            if len(set(listed)) != len(listed):
                wrong.append(f"{ds_dir.name}: duplicate title in asked.txt")
            planned_titles.update(listed)
        for sub in sorted(p for p in ds_dir.iterdir() if p.is_dir()):
            planned_titles.add(sub.name)
        for plan_file in sorted(ds_dir.glob("*@*.txt")):
            planned_titles.add(plan_file.stem)
        for title in sorted(planned_titles):
            sub = ds_dir / title
            plan_file = ds_dir / f"{title}.txt"
            expected_hours = {p.stem for p in sub.glob("*.json")} if sub.is_dir() else set()
            if plan_file.is_file():
                for line in plan_file.read_text(encoding="utf-8").splitlines():
                    parts = line.split("\t")
                    hr = parts[0]
                    expected_hours.add(hr)
                    if len(parts) == 3:
                        rf = sub / f"{hr}.json"
                        if not rf.is_file():
                            wrong.append(f"{title} {hr}: missing from replies despite plan")
                        else:
                            raw = rf.read_bytes()
                            if (len(raw), hashlib.sha256(raw).hexdigest()) != (int(parts[1]), parts[2]):
                                wrong.append(f"{title} {hr}: reply changed from plan")
            if wanted is not None:
                branch = title.rpartition("@")[2]
                expected_hours.update(wanted.get(branch, ()))
            for hr in sorted(expected_hours):
                if (title, hr) not in seen_keys:
                    wrong.append(f"{title} {hr}: missing from ours")
    print(f"{hours} answers, {held} cells, {names} names of countries and regions not compared, {refused} hours refused by the app, {len(wrong)} differ; " + ", ".join(f"{name}: {a} answers with {b} rows" for name, (a, b) in seen.items()))
    if absent:
        print("without a reply of the app, so not compared:", *sorted(absent))
    print(f"lines of temperatures: {len(ends)} hours, {len(bad_ends)} do not end at the rows", *bad_ends[:5])
    print(*[line for line in lines if line.startswith("~ ")], sep="\n")
    print("\n".join(wrong[:40]))
    return bool(wrong or bad_ends or absent) or not hours


def read_chart_index(path, wrong):
    entries = {}
    if not path.is_file():
        return entries
    for line in path.read_text(encoding="utf-8").splitlines():
        hour, rest = line.split("\t", 1)
        if hour in entries:
            wrong.append(f"{path.stem} {hour}: duplicate hour in {path.name}")
        entries[hour] = rest
    return entries


def check_chart_folder(folder, stem, entries, wrong, label):
    sub = folder / stem
    if not sub.is_dir():
        return
    on_disk = {p.stem for p in sub.glob("*.txt")}
    for extra in sorted(on_disk - entries.keys()):
        wrong.append(f"{stem} {extra}: present in {label}/{stem}/ but missing from {stem}.txt")
    for hour, rest in sorted(entries.items()):
        dump = sub / f"{hour}.txt"
        if not dump.is_file():
            wrong.append(f"{stem} {hour}: listed in {label}/{stem}.txt but missing {dump.name}")
            continue
        parts = rest.split("\t")
        if len(parts) == 2 and parts[0].isdigit() and len(parts[1]) == 64:
            raw = dump.read_bytes()
            if (len(raw), hashlib.sha256(raw).hexdigest()) != (int(parts[0]), parts[1]):
                wrong.append(f"{stem} {hour}: {label}/{stem}/{hour}.txt disagrees with {stem}.txt digest")


def lines(ours, replies, hours_file=None):
    """`parity_f1.main charts` against `reference charts`, both `--full on`: one digest for each hour, reach and history."""
    wrong, count, hours, empty = [], 0, 0, 0
    wanted = expected_hours_map(hours_file)
    chart_names = {path.name for path in replies.glob("*@*.txt")} | {path.name for path in ours.glob("*@*.txt")}
    for label, root in (("replies", replies), ("ours", ours)):
        asked_file = root / "asked.txt"
        if asked_file.is_file():
            listed = asked_file.read_text(encoding="utf-8").splitlines()
            if len(set(listed)) != len(listed):
                wrong.append(f"{label}/asked.txt has duplicate charts")
            for title in listed:
                fname = f"{title}.txt"
                chart_names.add(fname)
                if not (root / fname).is_file():
                    wrong.append(f"{label}: {fname} listed in asked.txt is missing")
    for name in sorted(chart_names):
        mine, theirs = ours / name, replies / name
        if not theirs.is_file():
            wrong.append(f"ours alone: {name}")
            continue
        if not mine.is_file():
            wrong.append(f"replies alone: {name}")
            continue
        count += 1
        a = read_chart_index(mine, wrong)
        b = read_chart_index(theirs, wrong)
        check_chart_folder(ours, theirs.stem, a, wrong, "ours")
        check_chart_folder(replies, theirs.stem, b, wrong, "replies")
        branch = theirs.stem.rpartition("@")[2]
        expected_set = set(a.keys()) | set(b.keys()) | (wanted.get(branch, set()) if wanted is not None else set())
        hours += len(b)
        for hour in sorted(expected_set):
            if hour not in a or hour not in b:
                wrong.append(f"{theirs.stem} {hour}: missing on {'ours' if hour not in a else 'replies'}")
                continue
            if a.get(hour) == b.get(hour):
                continue
            whole = [folder / theirs.stem / f"{hour}.txt" for folder in (ours, replies)]
            texts = [path.read_text(encoding="utf-8").splitlines() if path.is_file() else [] for path in whole]
            # Where the orders have reached no hour of a chart the app gives the frame alone, and ours says besides that nothing is dark.
            if len(texts[1]) == 1 and [line for line in texts[0] if not line.endswith(" known 1")] == texts[1]:
                empty += 1
            else:
                wrong.append(f"{theirs.stem} {hour}")
    print(f"{count} charts at {hours} hours, {empty} of them empty in both, {len(wrong)} differ", *wrong[:20], sep="\n")
    return bool(wrong) or not hours or empty == hours


def asks(ours, reads):
    own, app = ({line.split("\t")[0]: set(line.split("\t")[1].split()) for line in path.read_text(encoding="utf-8").splitlines() if "\t" in line} for path in (ours, reads))
    lacking, unknown = 0, 0
    for view in sorted(own):
        if view not in app:
            unknown += 1
            print(f"{view}: not among the reads")
        elif app[view] - own[view]:
            lacking += 1
            print(f"{view}: does not ask {' '.join(sorted(app[view] - own[view]))}")
    missing_views = sorted(app.keys() - own.keys())
    for view in missing_views:
        print(f"{view}: missing from ours")
    print(f"{len(own)} views, {lacking} lack something, {unknown} unknown, {len(missing_views)} missing")
    return bool(lacking or unknown or missing_views) or not own or not app


if __name__ == "__main__":
    what, ours, other = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
    hours_file = None
    if "--hours" in sys.argv[4:]:
        hours_file = pathlib.Path(sys.argv[sys.argv.index("--hours") + 1])
    if what == "asks":
        sys.exit(asks(ours, other))
    sys.exit({"rows": rows, "lines": lines}[what](ours, other, hours_file))
