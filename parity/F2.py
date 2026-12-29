import collections
import json
import pathlib
import re
import sys

START = re.compile(r"# \d|\? -?\d|missing |refused |\d+\t")
GAME_TEXT = "notRecorded|localisation "
FIGURES = {7: 100_000, 9: 1, 10: 100_000, 11: 100_000}


def blocks(path, empty=False):
    name, hour, rows = None, None, []
    for line in path.read_text(encoding="utf-8").removesuffix("\n").split("\n"):
        if line.startswith("@ "):
            if name:
                yield name, hour, rows
            name, hour = line[2:].rsplit(" ", 1)
            rows = []
        elif line or empty and rows:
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


def choice_line(cells, reasons, is_child):
    figures = [figure(cells[place], 1, reasons) for place in (0, 3, 5, 6, 7, 12)]
    if is_child:
        words, token, state = said(cells[1], reasons), "", cells[4]
    else:
        words, state = said(cells[2], reasons), cells[10]
        token = "" if isinstance(cells[11], dict) else cells[11]
    if isinstance(state, dict) and "reason" not in state:
        last = figure(state, 1, reasons)
        last = "chosen" if is_child and last.startswith(GAME_TEXT) else last
    else:
        last = "chosen" if is_child else state
    return "\t".join([*figures, words, token, last])


def told(cell, reasons):
    if not isinstance(cell, dict):
        return cell or ""
    kind, text = next((key, value) for key, value in cell.items() if key != "reason")
    return f"{kind}|{text}|{reasons[cell['reason']]}" if "reason" in cell else f"{kind}|{reasons[text]}"


def decision_line(cells, reasons, is_child):
    figures = [figure(cells[place], scale, reasons) for place, scale in ((0, 1), (3, 1), (4, 1), (6, 1), (7, 1), (8, 1), (9, 100_000), (10, 100_000), (14, 100_000))]
    words = told(cells[1], reasons) if is_child else ""
    token = "" if is_child or isinstance(cells[13], dict) else cells[13]
    return "\t".join([*figures, words, token, told(cells[5], reasons)])


def feed_line(cells, reasons, is_child):
    figures = [figure(cells[place], scale, reasons) for place, scale in ((0, 1), (4, 1), (5, 1), (6, 10_000_000), (7, 1))]
    kind = cells[1]["partial"] if isinstance(cells[1], dict) and "partial" in cells[1] else told(cells[1], reasons)
    return "\t".join([*figures, kind, "" if is_child else told(cells[2], reasons), told(cells[3], reasons)])


def rust_log(path):
    reply = json.loads(path.read_text(encoding="utf-8"))
    reasons = reply["reasons"]
    line_of = {"politics.decisions": decision_line, "politics.feed": feed_line}.get(reply["dataset"], choice_line)
    lines = [f"? {gap['first']['hour']} {gap['last']['hour']} {gap['kind']} {reasons[gap['reason']]}" for gap in reply["gaps"]]
    for row in reply["occurrences"]:
        amended = "-" if row["amended"] is None else row["amended"]
        lines.append(f"# {row['position']} {row['id']} {row['born']} {amended}")
        lines.append(line_of(row["cells"], reasons, False))
        lines += [line_of(child["cells"], reasons, True) for child in row["children"]]
    return [line.replace("\n", "\\n") for line in lines]


def same_line(own, other):
    left, right = own.split("\t"), other.split("\t")
    if len(left) == len(right) == 8:
        if left[5].startswith("partial|Country event|") and left[5].endswith(": ?") and right[5] in ("Country event", "Air ace event"):
            left[5] = right[5]  # the picture of the game's files was not asked about this event
        return own == other or left[7] == "?" and left[:7] == right[:7]
    if own == other or len(left) != 9 or len(right) != 9 or left[:8] != right[:8]:
        return own == other
    no_option = left[8] == "-" and right[8] == "notRecorded|The chosen option was not recorded"
    return no_option or right[8] == "chosen" and "|" not in left[8]


def whole_lines(rows):
    lines = []
    for row in rows:
        if START.match(row) or not lines:
            lines.append(row)
        else:
            lines[-1] += "\\n" + row
    return lines


def logs(ours, kept):
    hours, rows, wrong, aces, gaps, seen = 0, 0, 0, 0, collections.Counter(), set()
    for name, hour, lines in blocks(ours, True):
        key = (name, hour)
        if key in seen:
            print(f"{name} {hour}: duplicate log block")
            wrong += 1
            continue
        seen.add(key)
        reply = kept / name / f"{hour}.json"
        if not reply.is_file():
            print(f"{name} {hour}: the Rust app has no reply")
            wrong += 1
            continue
        lines, theirs = whole_lines(lines), rust_log(reply)
        hours += 1
        own, other = {line for line in lines if line.startswith("? ")}, {line for line in theirs if line.startswith("? ")}
        gaps.update(f"{name} ours alone: {line}" for line in own - other)
        gaps.update(f"{name} Rust alone: {line}" for line in other - own)
        gaps[f"{name} both"] += len(own & other)
        lines, theirs = [line for line in lines if line not in own], [line for line in theirs if line not in other]
        rows += sum(line.startswith("# ") for line in theirs)
        aces += sum("\tAir ace event\t" in line for line in lines)
        count = min(len(lines), len(theirs))
        place = next((at for at in range(count) if not same_line(lines[at], theirs[at])), None if len(lines) == len(theirs) else count)
        if place is not None:
            wrong += 1
            if wrong < 12:
                print(f"{name} {hour}: line {place} of {len(theirs)}, ours has {len(lines)}")
                for told in range(max(place - 2, 0), place + 3):
                    print("   ours", lines[told] if told < len(lines) else None)
                    print("   Rust", theirs[told] if told < len(theirs) else None)
    replies = sum(1 for _ in kept.glob("politics.*@*/*.json"))
    for line, count in gaps.most_common(12):
        print(f"gaps, {count} times: {line}")
    unlike = sum(count for line, count in gaps.items() if not line.endswith(" both"))
    print(f"{hours} hours of {replies} replies, {rows} rows of logs compared, {wrong} hours differ, {unlike} dark spans differ; {aces} air ace events alike")
    return 1 if wrong or unlike or hours != replies or not hours else 0


REASONS = ("notRecorded|", "partial|", "atLeast|")


def silent(whole, damaged):
    whole, damaged = (path.read_text(encoding="utf-8").split("\n") for path in (whole, damaged))
    if len(whole) != len(damaged):
        print(f"{len(whole)} lines whole, {len(damaged)} damaged: not the same rows")
        return 1
    differ, quiet, shown = 0, 0, collections.Counter()
    for own, other in zip(whole, damaged):
        if own == other:
            continue
        differ += 1
        left, right = own.split("\t"), other.split("\t")
        cells = [f"cell {at}: {a[:40]} -> {b[:60]}" for at, (a, b) in enumerate(zip(left, right)) if a != b and not b.startswith(REASONS)]
        if cells or len(left) != len(right):
            quiet += 1
            shown.update(cells or ["another number of cells"])
    for cell, count in shown.most_common(12):
        print(f"   {count} times {cell}")
    print(f"{len(whole)} lines, {differ} differ in the damaged recording, {quiet} of them hold something else and do not say why")
    return 1 if quiet else 0


def main():
    if sys.argv[1] == "silent":
        return silent(pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]))
    if sys.argv[1] == "logs":
        return logs(pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]))
    ours, kept = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    hours, rows, wrong, lost = 0, 0, 0, 0
    differing, seen = collections.Counter(), set()
    for name, hour, lines in blocks(ours):
        key = (name, hour)
        if key in seen:
            print(f"{name} {hour}: duplicate block")
            wrong += 1
            continue
        seen.add(key)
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


if __name__ == "__main__":
    sys.exit(main())
