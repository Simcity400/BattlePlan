import collections
import json
import pathlib
import sys

FIGURES = {7: 100_000, 9: 1, 10: 100_000, 11: 100_000}


def blocks(path):
    name, hour, rows = None, None, []
    for line in path.read_text(encoding="utf-8").split("\n"):
        if line.startswith("@ "):
            if name:
                yield name, hour, rows
            name, hour = line[2:].rsplit(" ", 1)
            rows = []
        elif line:
            rows.append(line)
    if name:
        yield name, hour, rows


def figure(cell, scale, reasons):
    if cell is None:
        return "-"
    if isinstance(cell, dict):
        kind, amount = next((key, value) for key, value in cell.items() if key != "reason")
        if "reason" not in cell:
            return f"{kind}|{reasons[amount]}"
        return f"{kind}|{round(amount * scale)}|{reasons[cell['reason']]}"
    return str(round(cell * scale))


def said(cell, reasons):
    if isinstance(cell, dict):
        return reasons[next(value for value in cell.values())]
    return cell or ""


def rust_rows(path):
    reply = json.loads(path.read_text(encoding="utf-8"))
    reading, reasons = reply["readings"][0], reply["reasons"]
    if "rows" not in reading:
        return None
    lines = []
    for row in reading["rows"]:
        cells = [row[0], row[3] or "", row[4] or ""]
        cells += [figure(row[place], scale, reasons) for place, scale in FIGURES.items()]
        lines.append("\t".join([*cells, said(row[8], reasons)]))
    return lines


def lost_twins(lines, theirs):
    known, twins = set(theirs), collections.defaultdict(list)
    for line in lines:
        key, part = line.split("\t")[:2]
        if key.count("/") == 2 and len(part) == 32:
            twins[key.split("/")[0], part].append(line)
    return {line for rows in twins.values() if len(rows) > 1 and any(row in known for row in rows) for line in rows if line not in known}


def main():
    ours, kept = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    hours, rows, wrong, lost = 0, 0, 0, 0
    differing = collections.Counter()
    for name, hour, lines in blocks(ours):
        reply = kept / name / f"{hour}.json"
        if not reply.is_file():
            print(f"{name} {hour}: the Rust app has no reply")
            wrong += 1
            continue
        theirs = rust_rows(reply)
        hours += 1
        if theirs is None:
            print(f"{name} {hour}: no rows in the reply of the Rust app; ours: {lines[:1]}")
            wrong += 1
            continue
        rows += len(theirs)
        twins = lost_twins(lines, theirs)
        lost += len(twins)
        lines = [line for line in lines if line not in twins]
        if lines == theirs:
            continue
        wrong += 1
        left, right = dict((line.split("\t")[0], line) for line in lines), dict((line.split("\t")[0], line) for line in theirs)
        told = 0
        for key in sorted(left.keys() | right.keys()):
            if left.get(key) != right.get(key):
                differing[key.split("/")[1] if "/" in key else "country"] += 1
                told += 1
                if told <= int(sys.argv[3] if len(sys.argv) > 3 else 3):
                    print(f"{name} {hour}\n   ours {left.get(key)}\n   Rust {right.get(key)}")
        print(f"{name} {hour}: {told} of {len(right)} rows differ" + ("" if told else "; the same rows in another order"))
    replies = sum(1 for folder in kept.iterdir() if folder.is_dir() for _ in folder.glob("*.json"))
    print(f"{hours} hours of {replies} replies, {rows} rows compared, {wrong} hours differ {dict(differing)}; {lost} rows that the Rust app lost to another of the same key")
    return 1 if wrong or hours != replies or not hours else 0


sys.exit(main())
