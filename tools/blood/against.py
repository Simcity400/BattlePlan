"""Holds what the end-to-end parts say to one version against what they said to an earlier one (Python 3.11+).

    python tools/blood/against.py BASE.json DIR

BASE.json is the table of the earlier version, one row for each part:
    {"rows": [{"case": NAME, "look": LOOK or null, "verdict": pass|fail|refused|left, "passed": N, "error": TEXT, "cause": TEXT, "owner": TEXT}, ..]}
DIR is what tools/blood/sweep.py wrote for the later one. What got worse comes first: a part that passed and doesn't any more, and
one that ends at an earlier step than before. Then what fails as it did, with its cause and owner, then what is mended. A part
without a verdict is named and never counted as mended or broken.

It ends with 0 only if nothing got worse, every part of the base has a verdict now, and each one that fails has an owner.
"""
import json
from pathlib import Path
import sys

import sweep

NONE = ("refused", "left")


def title(row):
    return row["case"] + (f"::{row['look']}" if row["look"] else "")


def compare(base, now):
    """The parts by what became of them. `base` and `now` are rows by title."""
    kinds = {kind: [] for kind in ("broken", "earlier", "new", "open", "same", "mended", "passes")}
    for name in sorted(base.keys() | now.keys()):
        was, row = base.get(name), now.get(name)
        verdict, before = row["verdict"] if row else "left", was["verdict"] if was else "left"
        if verdict in NONE:
            kind = "open"
        elif verdict == "pass":
            kind = "mended" if before == "fail" else "passes"
        elif before == "pass":
            kind = "broken"
        elif before == "fail":
            kind = "earlier" if row["passed"] < was["passed"] else "same"
        else:
            kind = "new"
        kinds[kind].append((name, was, row))
    return kinds


def receipts(folder):
    found = {}
    for file in (folder / "parts").glob("*.json"):
        row = json.loads(file.read_text(encoding="utf-8"))
        found[title(row)] = {**row, "verdict": sweep.verdict(row)}
    programs = {row["program"] for row in found.values()}
    if len(programs) > 1:
        raise ValueError(f"{folder} holds the answers of {len(programs)} programs")
    return found


def told(kinds):
    """The lines that say it, and whether the later version may stand in for the earlier one."""
    says = (("broken", "PASSED BEFORE, FAILS NOW"), ("earlier", "FAILS EARLIER THAN BEFORE"), ("new", "FAILS, had no verdict before"), ("open", "NO VERDICT"), ("same", "fails as before"), ("mended", "mended"))
    lines, unowned = [], 0
    for kind, words in says:
        for name, was, row in kinds[kind]:
            owner = (was or {}).get("owner") or ""
            line = f"{words}: {name}"
            if kind != "mended":
                line += f" {row['passed']}/{row['planned']}: {str(row['error'])[:300]}" if row else " never run"
            if kind == "same":
                unowned += not owner
                line += f" | {was.get('cause') or 'no cause known'} | {owner or 'NOBODY'}"
            lines.append(line)
    lines.append(", ".join(f"{len(rows)} {kind}" for kind, rows in kinds.items()))
    return lines, not any(kinds[kind] for kind in ("broken", "earlier", "new", "open")) and not unowned


def main(argv):
    if len(argv) != 2:
        sys.exit(__doc__)
    base = {title(row): row for row in json.loads(Path(argv[0]).read_text(encoding="utf-8"))["rows"]}
    lines, stands = told(compare(base, receipts(Path(argv[1]))))
    print("\n".join(lines))
    return int(not stands)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main(sys.argv[1:]))
