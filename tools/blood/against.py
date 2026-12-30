"""Holds what the end-to-end parts say to one version against what they said to an earlier one (Python 3.11+).

    python tools/blood/against.py BASE.json DIR                      says what became worse
    python tools/blood/against.py BASE.json DIR --base NEW.json      and writes the table that a still later version is held against

BASE.json is the table of the earlier version, one row for each part:
    {"rows": [{"case": NAME, "look": LOOK or null, "verdict": pass|fail|refused|left, "passed": N, "error": TEXT, "wrong": {NAME: HOW} or null,
               "cause": TEXT, "owner": TEXT}, ..]}
DIR is what tools/blood/sweep.py wrote for the later one. What got worse comes first: a part that passed and doesn't any more, one that
ends at an earlier step than before, one that ends at the same step with more wrong than before, and one that says something else than
before, for its known cause explains only what it said then. Then what fails as it did, with its cause and owner, then what is mended.
A part without a verdict is named and never counted as mended or broken.

How much is wrong is told by `wrong`: each picture with the number of its pixels that differ, each kept answer with a digest of what it is
now. Fewer of the same is no harm. A row without it, from before 28 December 2026, is held by the number in its error and the first name
there. Two errors are the same if only the folder of the run and the addresses of Python's own objects part them. A number that varies from
run to run, like a duration, is told as something else: read both lines.

NEW.json has the later version's rows, with the cause and the owner of those that fail as before, and the old row of a part without a
verdict. What became worse has nobody there until somebody has looked.

It ends with 0 only if nothing got worse, every part of the base has a verdict now, and each one that fails has an owner.
"""
import json
from pathlib import Path
import re
import sys

import sweep

NONE = ("refused", "left")
RUN = re.compile(r"(?:[A-Za-z]:)?/[^\s`'\"]*/asks-\w+/?")
LINE = re.compile(r"\s*\n\s*| {4,}")
ANSWERS = re.compile(r"(.*?)(\d+) of (\d+) are not what they were, first (.*)")
PIXELS = re.compile(r"Refused: ([\d,]+) differ, see .*")
ROW = ("case", "look", "verdict", "passed", "planned", "error", "wrong")
NAMED = 5
WORSE = ("broken", "earlier", "more", "other", "new", "open")


def title(row):
    return row["case"] + (f"::{row['look']}" if row["look"] else "")


def apart(error):
    """What an error says, line by line, without what is another one in each run. A kept table may have a line end as a blank."""
    text = re.sub(r"\\+", "/", str(error))
    return LINE.split(re.sub(r"\b0x[0-9a-fA-F]+", "0x", RUN.sub("", text)).strip())


def counted(error):
    """How much is wrong, the question that this number answers, and the first thing that is; or None for an error without a number."""
    said = apart(error)
    if found := PIXELS.fullmatch(said[0]):
        return int(found[1].replace(",", "")), "pixels", None
    if found := ANSWERS.fullmatch(said[0]):
        return int(found[2]), (found[1], found[3]), (found[4], said[2:3])
    return None


def part(error, other=None):
    """An error in one line, or what it says from shortly before the place where it leaves the other one."""
    text, beside = (" ".join(apart(one)) for one in (error, other or error))
    start = max(0, next((at for at, (mine, its) in enumerate(zip(text, beside)) if mine != its), 0) - 60)
    return ("..." if start else "") + text[start:start + 300]


def told_of(names):
    return "; ".join(names[:NAMED]) + (f"; and {len(names) - NAMED} more" if len(names) > NAMED else "")


def worse(was, row):
    """In what a part is worse that failed before and doesn't end earlier now: its kind and the words, or None if it fails as before."""
    other = "other", f"before {was['passed']}/{was.get('planned')}: {part(was['error'], row['error'])}"
    before, now = counted(was["error"]), counted(row["error"])
    if row["passed"] != was["passed"] or not before or not now:
        return None if row["passed"] == was["passed"] and apart(was["error"]) == apart(row["error"]) else other
    if before[1] != now[1]:
        return other
    if not was.get("wrong") or not row.get("wrong"):
        return ("more", f"{before[0]:,} -> {now[0]:,}") if now[0] > before[0] else None if before[2] == now[2] else other
    held = was["wrong"]
    more = [f"{name} {held.get(name, 0):,} -> {how:,}" if isinstance(how, int) else f"{name}: {how}" for name, how in row["wrong"].items()
            if name not in held or isinstance(held[name], int) and (not isinstance(how, int) or how > held[name])]
    changed = [name for name, how in row["wrong"].items() if isinstance(held.get(name), str) and how != held[name]]
    return ("more", told_of(more)) if more else ("other", f"another answer: {told_of(changed)}") if changed else None


def compare(base, now):
    """The parts by what became of them, each with its row of both versions and in what it is worse. `base` and `now` are rows by title."""
    kinds = {kind: [] for kind in ("broken", "earlier", "more", "other", "new", "open", "same", "mended", "passes")}
    for name in sorted(base.keys() | now.keys()):
        was, row = base.get(name), now.get(name)
        how, verdict, before = None, row["verdict"] if row else "left", was["verdict"] if was else "left"
        if verdict in NONE:
            kind = "open"
        elif verdict == "pass":
            kind = "mended" if before == "fail" else "passes"
        elif before == "pass":
            kind = "broken"
        elif before == "fail":
            kind, how = ("earlier", None) if row["passed"] < was["passed"] else worse(was, row) or ("same", None)
        else:
            kind = "new"
        kinds[kind].append((name, was, row, how))
    return kinds


def receipts(folder):
    found = {}
    for file in sorted((folder / "parts").glob("*.json")):
        row = json.loads(file.read_text(encoding="utf-8"))
        if title(row) in found:
            raise ValueError(f"{folder} holds two answers of {title(row)}: {file.name} is the second")
        found[title(row)] = {**row, "verdict": sweep.verdict(row)}
    programs = {row["program"] for row in found.values()}
    if len(programs) > 1:
        raise ValueError(f"{folder} holds the answers of {len(programs)} programs")
    return found


def told(kinds):
    """The lines that say it, and whether the later version may stand in for the earlier one."""
    says = (("broken", "PASSED BEFORE, FAILS NOW"), ("earlier", "FAILS EARLIER THAN BEFORE"), ("more", "MORE IS WRONG THAN BEFORE"), ("other", "FAILS OTHERWISE THAN BEFORE"), ("new", "FAILS, had no verdict before"), ("open", "NO VERDICT"), ("same", "fails as before"), ("mended", "mended"))
    lines, unowned = [], 0
    for kind, words in says:
        for name, was, row, how in kinds[kind]:
            owner = (was or {}).get("owner") or ""
            line = f"{words}: {name}"
            if kind != "mended":
                line += f" {row['passed']}/{row['planned']}: {part(row['error'], was['error'] if kind == 'other' else None)}" if row else " never run"
            if how:
                line += f" | {how}"
            if kind == "same":
                unowned += not owner
                line += f" | {was.get('cause') or 'no cause known'} | {owner or 'NOBODY'}"
            lines.append(line)
    lines.append(", ".join(f"{len(rows)} {kind}" for kind, rows in kinds.items()))
    return lines, not any(kinds[kind] for kind in WORSE) and not unowned


def next_base(kinds, program):
    """The table that a later version is held against."""
    rows = []
    for kind, parts in kinds.items():
        for _, was, row, _ in parts:
            known = {name: was.get(name) or "" for name in ("cause", "owner")} if kind == "same" else {"cause": "", "owner": ""}
            rows.append(was if kind == "open" and was else {name: row.get(name) for name in ROW} | known)
    return {"program": program, "rows": sorted(rows, key=title)}


def main(argv):
    if len(argv) != 2 and (len(argv) != 4 or argv[2] != "--base"):
        sys.exit(__doc__)
    base = {title(row): row for row in json.loads(Path(argv[0]).read_text(encoding="utf-8"))["rows"]}
    now = receipts(Path(argv[1]))
    kinds = compare(base, now)
    says, stands = told(kinds)
    print("\n".join(says))
    if len(argv) == 4:
        Path(argv[3]).write_text(json.dumps(next_base(kinds, next((row["program"] for row in now.values()), None)), indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    return int(not stands)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main(sys.argv[1:]))
