"""python taken.py CASES.cases TOLD.txt OUT.cases: more cases for divisions, out of a list that was written down already.

Every unit that an open choice offers is taken, every kind of battalion is put into the last column of every template of its hour, and the panel of combat figures is scrolled to its end: what a new group of battalions costs and the arrow behind the
combat width stand nowhere else. Without these a wrong value in either was not found (26 December)."""
import json
import sys
from urllib.parse import quote, unquote

cases, told, out = sys.argv[1:4]
known = {line.split(" ")[0]: line.rstrip("\n").split(" ") for line in open(cases, encoding="utf-8") if " division " in line}
seen, lines, case = set(), [], None
battalions = {}


def add(case, state):
    lines.append(" ".join([f"t{len(lines):04}", *case[1:5], state, *case[6:11], "info/combat_stats=99"]))


for line in open(told, encoding="utf-8"):
    words = line.rstrip("\n").split(" ")
    if words[0] == "case":
        case = known.get(words[1])
    if case is None or words[0] != "region" or not words[1].startswith("designerregimentswindow:"):
        continue
    # The state that a click leads to is a word of its own; a unit that is taken closes the choice.
    for state in words:
        plain = unquote(state)
        if not plain.startswith('{"e":') or '"o":' in plain or (case[2], case[3], state) in seen:
            continue
        seen.add((case[2], case[3], state))
        add(case, state)
        (kind, _, _), unit = json.loads(plain)["e"][-1]
        # Units that a country has changed for itself are nobody else's.
        if kind == 0 and unit and unit[1] == 0:
            battalions.setdefault(case[2], set()).add(unit[0])
for case in {(own[2], own[3]): own for own in known.values() if own[5] == "~"}.values():
    for token in sorted(battalions.get(case[2], ())):
        # The lists spell a byte with small letters.
        add(case, quote(json.dumps({"e": [[[0, 4, 0], [token, 0]]]}, separators=(",", ":")), safe=",").lower())
open(out, "w", encoding="utf-8", newline="\n").write("\n".join(lines) + "\n")
print(len(lines), "cases")
