"""Writes places.blood for `parity_collector limits`: which places of the game's program each callback asks about, by the source of the collector and of the engine. A made-up memory puts them where a callback looks for them, or none would come
past its first question.

    python limits.py"""
import collections
from pathlib import Path
import re

here = Path(__file__).resolve().parent
packages = here.parents[2] / "pkg"
FUNCTION = re.compile(r"(?:@\w+(?:\([^)]*\))? )*(?:pub |priv )*fn ([\w.]+)")
CONSTANT = re.compile(r"(?:pub |priv )*const ([\w.]+): (?:exe\.Rva|\[exe\.Rva; \d+\]) = ")
CALL = re.compile(r"(?<![\w.])((?:[a-z_]+\.)*(?:[A-Z]\w*\.)?[a-z_]\w*)\s*[(<]|\.([a-z_]\w*)\(")

functions, places = collections.defaultdict(list), collections.defaultdict(set)
for path in [*sorted((packages / "collector").rglob("*.blood")), *sorted((packages / "engine").rglob("*.blood"))]:
    if path.name.endswith("_tests.blood") or path.name in ("callbacks_made.blood", "notes_made.blood"):
        continue
    text = "\n".join(line.partition("//")[0] if line.lstrip().startswith("//") else line for line in path.read_text(encoding="utf-8").splitlines())
    if not (named := re.search(r"^namespace (\S+)", text, re.M)):
        continue
    space = named[1]
    for piece in re.split(r"\n(?=\S)", text):
        piece = re.sub(r"^(@[^\n]*\n)+", "", piece)
        if found := CONSTANT.match(piece):
            places[found[1].rpartition(".")[2]] |= {int(one.replace("_", ""), 16) for one in re.findall(r"at: 0x([0-9a-f_]+)", piece)}
        elif found := FUNCTION.match(piece):
            functions[found[1].rpartition(".")[2]].append((space, found[1], piece))


def callees(space, body):
    for whole, method in CALL.findall(body):
        name = (whole or method).rpartition(".")[2]
        known = functions.get(name, ())
        folder = whole.rpartition(".")[0]
        near = [one for one in known if folder and (one[0] == folder or f"{one[0]}.{one[1]}" == whole)] or [one for one in known if one[0] == space]
        yield from near or (known if len(known) <= 2 else ())


def asked(space, name):
    seen, todo, found = set(), [one for one in functions[name] if one[0] == space], set()
    while todo and len(seen) < 400:
        one = todo.pop(0)
        if one[:2] in seen:
            continue
        seen.add(one[:2])
        found |= {int(place.replace("_", ""), 16) for place in re.findall(r"exe\.Rva \{ at: 0x([0-9a-f_]+)", one[2])}
        for word in re.findall(r"\b([A-Z][A-Z0-9_]{3,})\b", one[2]):
            found |= places.get(word, set()) if len(places.get(word, ())) < 12 else set()
        todo += callees(space, one[2])
    return found


tables = {place for name, those in places.items() if "VTABLE" in name for place in those}
rows, number = [], 0
for path in sorted((packages / "collector").rglob("hooks.def")):
    folder = path.parent.relative_to(packages / "collector").as_posix()
    if folder in ("core", "native"):
        continue
    for line in path.read_text(encoding="utf-8").splitlines():
        kind, _, rest = line.partition("(")
        if kind in ("FAMILY", "MARKS", "NOTE", "OWN", "PASS") or not line.strip():
            continue
        name = rest.partition(",")[0].strip()
        own = set().union(*(asked("collector." + folder.replace("/", "."), f"{name}_{when}") for when in ("before", "after", "notice")))
        classes, others = sorted(own & tables), sorted(own - tables)
        rows.append(f"        {number} => ([{', '.join(map(hex, classes))}], [{', '.join(map(hex, others))}])\n")
        number += 1
(here / "places.blood").write_text(f"""/// Written by limits.py from the source of the collector and of the engine. Change those.
namespace parity_collector

/// The classes that the callbacks of a line ask about, and the other places of the program that they know.
fn places_of(line: u64) -> (Vec<u64>, Vec<u64>) {{
    match line {{
{"".join(rows)}        _ => ([], [])
    }}
}}
""", encoding="utf-8", newline="\n")
print(number, "lines,", sum("([]," not in row for row in rows), "with a class")
