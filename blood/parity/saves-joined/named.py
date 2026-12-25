"""Which of the changed cells the reports named: python named.py WORK BASE CHANGES.TSV NAME ..

For each table of CHANGES.TSV (saves_change.exe wrote it): how many lines of the report changed in the groups that bear its name, or that show the
changed number as recorded. BASE and NAME are reports WORK/NAME.rust and WORK/NAME.ours; where the two of a NAME differ, both counts stand there.
"""
import collections
import pathlib
import re
import sys

work, base, changes, names = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4:]


def told(path):
    """Each line with the group above it."""
    out, group = collections.Counter(), ""
    for line in path.read_text(encoding="utf-8", errors="replace").split("\n"):
        if line.startswith(("Oracle elapsed", "Content verified", "{", "refused")):
            continue
        if not line.startswith("    "):
            group = line
        out[(group, line)] += 1
    return out


def words(text):
    return set(re.findall(r"\w+", text))


before = {side: told(work / f"{base}.{side}") for side in ("rust", "ours") if (work / f"{base}.{side}").exists()}
rows = collections.defaultdict(list)
for line in open(changes, encoding="utf-8"):
    name, table, field, key, was, new = line.rstrip("\n").split("\t")
    rows[(name, table)].append((field, key, was, new))
totals, silent = collections.Counter(), []
for name in names:
    counts = {}
    for side in ("rust", "ours"):
        if not (work / f"{name}.{side}").exists():
            continue
        report = told(work / f"{name}.{side}")
        reference = before.get(side, before["rust"])
        changed = list((report - reference).keys()) + list((reference - report).keys())
        by_word = collections.Counter(word for group, line in changed for word in words(group.split(": ")[0]) | words(line.split(": ")[0]))
        shown = set(re.findall(r"replay (?:Some\()?(-?\d+)", "\n".join(line for _, line in changed)))
        counts[side] = (len(changed), {table: (by_word[table], sum(new in shown for _, _, _, new in cells)) for (one, table), cells in rows.items() if one == name})
    lines = {side: count[0] for side, count in counts.items()}
    print(name, "changed lines", lines, "equal" if len({str(count[1]) for count in counts.values()}) == 1 else "NOT EQUAL")
    for table, (grouped, numbers) in counts["rust"][1].items():
        totals["tables"] += 1
        totals["cells"] += len(rows[(name, table)])
        totals["numbers shown"] += numbers
        if grouped or numbers:
            totals["tables named"] += 1
        else:
            silent.append(table)
print(dict(totals))
print("never named:", " ".join(sorted(silent)))
